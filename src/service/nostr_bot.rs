use crate::{
    db::{self, main::conf::schema::Conf, main::element::schema::Element},
    service::nostr::clean_name,
    Result,
};

use deadpool_sqlite::Pool;
use nostr::event::{EventBuilder, FinalizeEventAsync, Kind, Tag};
use nostr::key::{Keys, PublicKey};
use nostr::nips::nip19::ToBech32;
use nostr::nips::nip46::NostrConnectUri;
use nostr_connect::client::NostrConnect;
use nostr_sdk::client::Client;
use tracing::{info, warn};

use std::time::Duration;

// Where BTC Map's notes go. Big general-purpose relays that accept notes from
// anyone, so followers on most clients see them.
const RELAYS: [&str; 3] = [
    "wss://relay.damus.io",
    "wss://nos.lol",
    "wss://relay.primal.net",
];

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

// How long the bunker gets to answer each request (connect, get_public_key,
// sign_event), relay round trip included
const BUNKER_TIMEOUT: Duration = Duration::from_secs(30);

/// Announces a paid boost from BTC Map's Nostr account, in the background.
/// Does nothing for a place without a usable name (see [`boost_note`]), or
/// while conf.nostr_bunker_uri is empty. BTC Map's bunker signs the note
/// (NIP-46), so the API never holds the account's nsec. A bunker or relay
/// failure is logged and never fails the invoice that triggered it.
pub async fn post_boost(element: &Element, pool: &Pool) {
    let Some(note) = boost_note(element) else {
        return;
    };
    let conf = match db::main::conf::queries::select(pool).await {
        Ok(conf) => conf,
        Err(e) => {
            warn!(error = %e, "failed to load conf, not posting boost to nostr");
            return;
        }
    };
    let Some(signer) = bunker_signer(&conf) else {
        return;
    };
    actix_web::rt::spawn(async move {
        let posted = publish(&signer, note, &RELAYS).await;
        signer.shutdown().await;
        if let Err(e) = posted {
            warn!(error = %e, "failed to post boost to nostr");
        }
    });
}

// The client key is the API's own identity towards the bunker, not the
// account's key. It must stay the same: the bunker approves it on the first
// connect, and the URI's secret is meant to work only once.
fn bunker_signer(conf: &Conf) -> Option<NostrConnect> {
    if conf.nostr_bunker_uri.is_empty() {
        return None;
    }
    let signer = NostrConnectUri::parse(&conf.nostr_bunker_uri)
        .map_err(|e| format!("nostr_bunker_uri: {e}"))
        .and_then(|uri| {
            let client_keys = Keys::parse(&conf.nostr_bunker_client_key)
                .map_err(|e| format!("nostr_bunker_client_key: {e}"))?;
            NostrConnect::new(uri, client_keys, BUNKER_TIMEOUT, None).map_err(|e| e.to_string())
        });
    match signer {
        Ok(signer) => Some(signer),
        Err(e) => {
            warn!(error = %e, "invalid nostr bunker conf, not posting boost to nostr");
            None
        }
    }
}

/// The note for a freshly boosted place. Name and city come from OSM, which
/// anyone can edit, and a boost would publish them under BTC Map's name: they
/// lose their `#`s (no hashtags) and are cleaned like usernames (one line, no
/// invisible characters, capped). None when there is no name, or when the name
/// or city holds anything a client would turn into a link, mention or invoice.
/// A valid contact:nostr key gets mentioned, so the merchant sees the note and
/// can repost it.
fn boost_note(element: &Element) -> Option<EventBuilder> {
    let name = ["name:en", "name"]
        .into_iter()
        .map(|tag| note_text(element.overpass_data.tag(tag)))
        .find(|name| !name.is_empty())?;
    let city = note_text(element.overpass_data.tag("addr:city"));
    if has_link(&name) || has_link(&city) {
        info!(
            element_id = element.id,
            "boosted place's name or city looks like a link, not posting to nostr"
        );
        return None;
    }
    let place = if city.is_empty() {
        name
    } else {
        format!("{name} in {city}")
    };
    let merchant = PublicKey::parse(element.overpass_data.tag("contact:nostr")).ok();

    let mut content = format!("⚡ {place} just got boosted on BTC Map!\n");
    if let Some(npub) = merchant.and_then(|it| it.to_bech32().ok()) {
        content.push_str(&format!("nostr:{npub}\n"));
    }
    content.push_str(&format!(
        "\nhttps://btcmap.org/merchant/{}\n\n#bitcoin #btcmap",
        element.id,
    ));

    let note = EventBuilder::new(Kind::TextNote, content)
        .tag(Tag::hashtag("bitcoin"))
        .tag(Tag::hashtag("btcmap"))
        .tag_maybe(merchant.map(Tag::public_key));
    Some(note)
}

fn note_text(osm: &str) -> String {
    clean_name(&osm.replace('#', ""))
}

// URLs (scheme or www.), bare domains, URIs such as nostr: or lightning:, and
// bech32 keys, notes and invoices. A dot followed by a space ("St. John's") or
// a non-letter ending ("No.1", "2.0") is not a domain.
fn has_link(text: &str) -> bool {
    const BECH32: [&str; 8] = [
        "npub1",
        "nsec1",
        "note1",
        "nevent1",
        "nprofile1",
        "naddr1",
        "lnbc",
        "lnurl",
    ];
    text.split_whitespace().any(|word| {
        let word = word
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        let domain = word.rsplit_once('.').is_some_and(|(host, tld)| {
            !host.is_empty() && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
        });
        word.contains(':')
            || word.starts_with("www.")
            || domain
            || BECH32.iter().any(|prefix| word.starts_with(prefix))
    })
}

async fn publish(signer: &NostrConnect, note: EventBuilder, relays: &[&str]) -> Result<()> {
    let event = note
        .finalize_async(signer)
        .await
        .map_err(|e| e.to_string())?;
    let client = Client::new();
    for relay in relays {
        client.add_relay(*relay).await.map_err(|e| e.to_string())?;
    }
    client.connect().and_wait(CONNECT_TIMEOUT).await;
    let output = client.send_event(&event).await;
    client.shutdown().await;
    let output = output.map_err(|e| e.to_string())?;
    if output.success.is_empty() {
        return Err(format!("no relay accepted the note: {:?}", output.failed).into());
    }
    info!(
        event_id = %output.value,
        relays = output.success.len(),
        "posted boost to nostr",
    );
    Ok(())
}

#[cfg(test)]
mod test {
    use super::{boost_note, bunker_signer, publish};
    use crate::{
        db::{self, main::conf::schema::Conf, main::test::pool},
        service::overpass::OverpassElement,
        Result,
    };

    use actix_web::test;
    use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind};
    use nostr::filter::Filter;
    use nostr::key::{AsyncGetPublicKey, Keys, PublicKey};
    use nostr::nips::nip19::ToBech32;
    use nostr::nips::nip46::{NostrConnectRequest, NostrConnectUri};
    use nostr_connect::client::NostrConnect;
    use nostr_connect::signer::{
        NostrConnectKeys, NostrConnectRemoteSigner, NostrConnectSignerActions,
    };
    use nostr_sdk::client::Client;
    use nostr_sdk::local_relay::MockRelay;

    use std::time::Duration;

    fn sign(element: &db::main::element::schema::Element) -> Event {
        boost_note(element)
            .unwrap()
            .finalize(&Keys::generate())
            .unwrap()
    }

    fn hashtags(event: &Event) -> Vec<&str> {
        event.tags.hashtags().collect()
    }

    #[test]
    async fn boost_note_names_the_place_and_links_it() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(
            OverpassElement::mock_with_tags(
                1,
                &[("name", "Satoshi Cafe"), ("addr:city", "Lugano")],
            ),
            &pool,
        )
        .await?;
        let event = sign(&element);
        assert_eq!(
            event.content,
            format!(
                "⚡ Satoshi Cafe in Lugano just got boosted on BTC Map!\n\nhttps://btcmap.org/merchant/{}\n\n#bitcoin #btcmap",
                element.id,
            ),
        );
        assert_eq!(hashtags(&event), vec!["bitcoin", "btcmap"]);
        assert!(event.tags.public_keys().next().is_none());
        Ok(())
    }

    #[test]
    async fn boost_note_mentions_a_valid_merchant_key() -> Result<()> {
        let pool = pool();
        let merchant = Keys::generate().public_key();
        let npub = merchant.to_bech32().unwrap();
        let element = db::main::element::queries::insert(
            OverpassElement::mock_with_tags(
                1,
                &[("name", "Satoshi Cafe"), ("contact:nostr", npub.as_str())],
            ),
            &pool,
        )
        .await?;
        let event = sign(&element);
        assert!(event.content.contains(&format!("\nnostr:{npub}\n")));
        assert_eq!(event.tags.public_keys().collect::<Vec<_>>(), vec![merchant]);
        Ok(())
    }

    #[test]
    async fn boost_note_ignores_an_invalid_merchant_key() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(
            OverpassElement::mock_with_tags(
                1,
                &[("name", "Satoshi Cafe"), ("contact:nostr", "@satoshicafe")],
            ),
            &pool,
        )
        .await?;
        let event = sign(&element);
        assert!(!event.content.contains("nostr:"));
        assert!(event.tags.public_keys().next().is_none());
        Ok(())
    }

    #[test]
    async fn boost_note_keeps_osm_names_on_one_line() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(
            OverpassElement::mock_with_tags(1, &[("name", "Satoshi\n\nCafe\u{202E}")]),
            &pool,
        )
        .await?;
        let event = sign(&element);
        assert!(event
            .content
            .starts_with("⚡ Satoshi Cafe just got boosted"));
        Ok(())
    }

    #[test]
    async fn boost_note_skips_places_without_a_name() -> Result<()> {
        let pool = pool();
        let unnamed =
            db::main::element::queries::insert(OverpassElement::mock_with_tags(1, &[]), &pool)
                .await?;
        assert!(boost_note(&unnamed).is_none());
        let blank = db::main::element::queries::insert(
            OverpassElement::mock_with_tags(2, &[("name", " \u{200B}\n")]),
            &pool,
        )
        .await?;
        assert!(boost_note(&blank).is_none());
        Ok(())
    }

    async fn note_for(id: i64, tags: &[(&str, &str)]) -> Result<Option<String>> {
        let pool = pool();
        let element =
            db::main::element::queries::insert(OverpassElement::mock_with_tags(id, tags), &pool)
                .await?;
        Ok(boost_note(&element).map(|note| note.finalize(&Keys::generate()).unwrap().content))
    }

    #[test]
    async fn boost_note_skips_osm_text_a_client_would_link() -> Result<()> {
        for name in [
            "Visit https://example.com",
            "Cafe www.example.com",
            "example.com",
            "Cafe nostr:npub1abc",
            "npub1abc Cafe",
            "Pay lnbc10u1xyz",
            "mailto:me",
        ] {
            assert_eq!(note_for(1, &[("name", name)]).await?, None, "{name}");
        }
        assert_eq!(
            note_for(1, &[("name", "Satoshi Cafe"), ("addr:city", "example.com")]).await?,
            None,
        );
        Ok(())
    }

    #[test]
    async fn boost_note_keeps_ordinary_names_with_dots() -> Result<()> {
        for name in ["St. John's Cafe", "No.1 Bakery", "Cafe 2.0"] {
            let note = note_for(1, &[("name", name)]).await?;
            assert!(
                note.is_some_and(|it| it.starts_with(&format!("⚡ {name} just"))),
                "{name}"
            );
        }
        Ok(())
    }

    #[test]
    async fn boost_note_drops_hashes_from_osm_text() -> Result<()> {
        let note = note_for(1, &[("name", "Bar #1"), ("addr:city", "#Lugano")]).await?;
        assert!(note.is_some_and(|it| it.starts_with("⚡ Bar 1 in Lugano just")));
        Ok(())
    }

    #[test]
    async fn bunker_signer_needs_a_bunker_uri_and_a_client_key() {
        let mut conf = Conf::default();
        assert!(bunker_signer(&conf).is_none());
        conf.nostr_bunker_client_key = Keys::generate().secret_key().to_bech32().unwrap();
        conf.nostr_bunker_uri = "not-a-uri".into();
        assert!(bunker_signer(&conf).is_none());
        conf.nostr_bunker_uri = format!(
            "bunker://{}?relay=wss://relay.example.com&secret=s3cret",
            Keys::generate().public_key().to_hex(),
        );
        assert!(bunker_signer(&conf).is_some());
        conf.nostr_bunker_client_key = "not-a-key".into();
        assert!(bunker_signer(&conf).is_none());
    }

    // A local stand-in for BTC Map's bunker. Grants what the API needs and
    // nothing else: connecting, the account's public key, and signing text notes
    // (unless refuse_notes).
    struct Bunker {
        refuse_notes: bool,
    }

    impl NostrConnectSignerActions for Bunker {
        fn approve(&self, _client: &PublicKey, req: &NostrConnectRequest) -> bool {
            match req {
                NostrConnectRequest::Connect { .. } | NostrConnectRequest::GetPublicKey => true,
                NostrConnectRequest::SignEvent(unsigned) => {
                    !self.refuse_notes && unsigned.kind == Kind::TextNote
                }
                _ => false,
            }
        }
    }

    // Starts a bunker for `account` on the relay at `url` and returns its URI
    // once it answers. Relays don't keep NIP-46 requests (they're ephemeral),
    // so a request sent before the bunker has subscribed would be lost.
    async fn run_bunker(account: &Keys, url: &str, refuse_notes: bool) -> Result<NostrConnectUri> {
        let bunker = NostrConnectRemoteSigner::new(
            NostrConnectKeys::new(Keys::generate(), account.clone()),
            [url],
            Some("s3cret".into()),
            None,
        )
        .map_err(|e| e.to_string())?;
        let uri = bunker.bunker_uri();
        actix_web::rt::spawn(async move { bunker.serve(Bunker { refuse_notes }).await });
        for _ in 0..50 {
            let probe = NostrConnect::new(
                uri.clone(),
                Keys::generate(),
                Duration::from_millis(200),
                None,
            )
            .map_err(|e| e.to_string())?;
            let answered = probe.get_public_key_async().await.is_ok();
            probe.shutdown().await;
            if answered {
                return Ok(uri);
            }
        }
        Err("the bunker never answered".to_string().into())
    }

    // Posts like post_boost does: a fresh signer with the same client key each time
    async fn post(uri: &NostrConnectUri, client_keys: &Keys, text: &str, url: &str) -> Result<()> {
        let signer = NostrConnect::new(
            uri.clone(),
            client_keys.clone(),
            Duration::from_secs(10),
            None,
        )
        .map_err(|e| e.to_string())?;
        let posted = publish(&signer, EventBuilder::new(Kind::TextNote, text), &[url]).await;
        signer.shutdown().await;
        posted
    }

    async fn notes_by(account: &Keys, url: &str) -> Result<Vec<String>> {
        let reader = Client::new();
        reader.add_relay(url).await.map_err(|e| e.to_string())?;
        reader.connect().await;
        let notes = reader
            .fetch_events(
                Filter::new()
                    .author(account.public_key())
                    .kind(Kind::TextNote),
            )
            .timeout(Duration::from_secs(5))
            .await
            .map_err(|e| e.to_string())?;
        reader.shutdown().await;
        let mut texts: Vec<String> = notes.into_iter().map(|it| it.content).collect();
        texts.sort();
        Ok(texts)
    }

    #[test]
    async fn publish_posts_notes_the_bunker_signs() -> Result<()> {
        let relay = MockRelay::run().await.map_err(|e| e.to_string())?;
        let url = relay.url().await.to_string();
        let account = Keys::generate();
        let uri = run_bunker(&account, &url, false).await?;
        let client_keys = Keys::generate();
        post(&uri, &client_keys, "first", &url).await?;
        post(&uri, &client_keys, "second", &url).await?;
        assert_eq!(notes_by(&account, &url).await?, vec!["first", "second"]);
        Ok(())
    }

    #[test]
    async fn publish_posts_nothing_when_the_bunker_refuses() -> Result<()> {
        let relay = MockRelay::run().await.map_err(|e| e.to_string())?;
        let url = relay.url().await.to_string();
        let account = Keys::generate();
        let uri = run_bunker(&account, &url, true).await?;
        assert!(post(&uri, &Keys::generate(), "hello", &url).await.is_err());
        assert!(notes_by(&account, &url).await?.is_empty());
        Ok(())
    }
}

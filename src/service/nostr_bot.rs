use crate::{
    db::{self, main::conf::schema::Conf, main::element::schema::Element},
    service::nostr::clean_name,
    Result,
};

use deadpool_sqlite::Pool;
use nostr::event::{EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::key::{Keys, PublicKey};
use nostr::nips::nip19::ToBech32;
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

/// Announces a paid boost from BTC Map's Nostr account, in the background.
/// Does nothing for a place without a usable name (see [`boost_note`]), or
/// while conf.nostr_bot_nsec is empty. A relay failure is logged and never fails the invoice that
/// triggered it.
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
    let Some(keys) = bot_keys(&conf) else {
        return;
    };
    actix_web::rt::spawn(async move {
        if let Err(e) = publish(&keys, note, &RELAYS).await {
            warn!(error = %e, "failed to post boost to nostr");
        }
    });
}

fn bot_keys(conf: &Conf) -> Option<Keys> {
    if conf.nostr_bot_nsec.is_empty() {
        return None;
    }
    match Keys::parse(&conf.nostr_bot_nsec) {
        Ok(keys) => Some(keys),
        Err(e) => {
            warn!(error = %e, "nostr_bot_nsec is not a valid secret key");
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

async fn publish(keys: &Keys, note: EventBuilder, relays: &[&str]) -> Result<()> {
    let event = note.finalize(keys).map_err(|e| e.to_string())?;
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
    use super::{boost_note, bot_keys, publish};
    use crate::{
        db::{self, main::conf::schema::Conf, main::test::pool},
        service::overpass::OverpassElement,
        Result,
    };

    use actix_web::test;
    use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind};
    use nostr::key::Keys;
    use nostr::nips::nip19::ToBech32;
    use nostr_sdk::local_relay::MockRelay;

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
    async fn bot_keys_needs_a_valid_nsec() {
        let mut conf = Conf::default();
        assert!(bot_keys(&conf).is_none());
        conf.nostr_bot_nsec = "not-a-key".into();
        assert!(bot_keys(&conf).is_none());
        let keys = Keys::generate();
        conf.nostr_bot_nsec = keys.secret_key().to_bech32().unwrap();
        assert_eq!(
            bot_keys(&conf).map(|it| it.public_key()),
            Some(keys.public_key())
        );
    }

    #[test]
    async fn publish_gets_the_note_accepted_by_a_relay() -> Result<()> {
        let relay = MockRelay::run().await.map_err(|e| e.to_string())?;
        let url = relay.url().await.to_string();
        let note = EventBuilder::new(Kind::TextNote, "hello");
        publish(&Keys::generate(), note, &[url.as_str()]).await
    }
}

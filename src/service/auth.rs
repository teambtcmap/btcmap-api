use crate::Result;
use argon2::Argon2;
use argon2::PasswordHasher;
use names::Generator;
use names::Name;
use uuid::Uuid;

pub const MIN_PASSWORD_LENGTH: usize = 12;
pub const MAX_PASSWORD_LENGTH: usize = 64;

/// How many generated names a sign-up tries before giving up.
pub const GENERATED_NAME_ATTEMPTS: u8 = 5;

/// How many attempts a preferred (profile) name yields: itself, then with
/// 2, 3, … appended up to this number.
const PREFERRED_NAME_ATTEMPTS: u8 = 5;

/// The usernames to try for a new account, in order: the normalized
/// preferred name, then it with 2, 3, … appended (shortening the base so it
/// stays within `max_chars`), then generated names. Every candidate uses only
/// lowercase ASCII letters, digits and `_`.
pub fn new_username_candidates(
    preferred_name: Option<&str>,
    max_chars: usize,
) -> impl Iterator<Item = String> + '_ {
    let from_preferred = preferred_name.into_iter().flat_map(move |base| {
        (1..=PREFERRED_NAME_ATTEMPTS).map(move |n| match n {
            1 => base.to_string(),
            n => {
                let suffix = n.to_string();
                let base: String = base
                    .chars()
                    .take(max_chars.saturating_sub(suffix.len()))
                    .collect();
                format!("{base}{suffix}")
            }
        })
    });
    let generated = random_usernames().take(GENERATED_NAME_ATTEMPTS.into());
    from_preferred.chain(generated)
}

/// Random usernames from the `names` crate, with underscores as separators
/// (e.g. `wandering_otter_0042`). Only lowercase ASCII letters, digits and `_`
/// are used.
pub fn random_usernames() -> impl Iterator<Item = String> {
    Generator::with_naming(Name::Numbered).map(|name| name.replace('-', "_"))
}

/// Normalizes a username supplied for a new account. Only ASCII letters,
/// digits and `_` are allowed; the result is lowercased. Returns `None` for an
/// empty or otherwise invalid username.
pub fn normalize_new_username(username: &str) -> Option<String> {
    if username.is_empty()
        || !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    Some(username.to_ascii_lowercase())
}

/// Argon2 hash of `password`, in PHC string format, as stored in
/// `user.password`.
pub fn hash_password(password: &str) -> Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|e| e.to_string().into())
}

/// A password nobody knows, hashed: every account has one, so an empty
/// password can never stand in for a credential.
pub fn random_password_hash() -> Result<String> {
    hash_password(&Uuid::new_v4().to_string())
}

#[cfg(test)]
mod test {
    use super::{normalize_new_username, random_usernames};

    #[test]
    fn random_usernames_use_underscores() {
        for name in random_usernames().take(50) {
            assert!(name.contains('_'), "no underscore in {name}");
            assert!(!name.contains('-'), "hyphen in {name}");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "invalid character in {name}"
            );
        }
    }

    #[test]
    fn normalize_new_username_lowercases_letters_and_keeps_underscores_and_digits() {
        assert_eq!(normalize_new_username("John"), Some("john".into()));
        assert_eq!(
            normalize_new_username("John_Doe2"),
            Some("john_doe2".into())
        );
        assert_eq!(normalize_new_username("_ALICE_"), Some("_alice_".into()));
    }

    #[test]
    fn normalize_new_username_rejects_invalid_characters() {
        for name in [
            "",
            "john-doe",
            "john.doe",
            "john doe",
            "joão",
            "john@example.com",
        ] {
            assert_eq!(normalize_new_username(name), None, "{name}");
        }
    }
}

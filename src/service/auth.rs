use crate::Result;
use argon2::Argon2;
use argon2::PasswordHasher;
use names::Generator;
use names::Name;
use uuid::Uuid;

pub const MIN_PASSWORD_LENGTH: usize = 12;
pub const MAX_PASSWORD_LENGTH: usize = 64;

/// Random usernames from the `names` crate, with underscores as separators
/// (e.g. `wandering_otter_0042`).
pub fn random_usernames() -> impl Iterator<Item = String> {
    Generator::with_naming(Name::Numbered).map(|name| name.replace('-', "_"))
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
    use super::random_usernames;

    #[test]
    fn random_usernames_use_underscores() {
        for name in random_usernames().take(50) {
            assert!(name.contains('_'), "no underscore in {name}");
            assert!(!name.contains('-'), "hyphen in {name}");
        }
    }
}

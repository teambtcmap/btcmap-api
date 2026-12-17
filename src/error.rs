use std::fmt::{Display, Formatter};

#[derive(Debug)]
pub enum Error {
    Other(String),
    /// A username that differs only by case from an existing account.
    NameTaken,
    IO(std::io::Error),
    Rusqlite(rusqlite::Error),
    Reqwest(reqwest::Error),
    SerdeJson(serde_json::Error),
    TimeFormat(time::error::Format),
    DeadpoolPool(deadpool_sqlite::PoolError),
    DeadpoolInteract(deadpool_sqlite::InteractError),
    DeadpoolConfig(deadpool_sqlite::ConfigError),
    DeadpoolBuild(deadpool_sqlite::BuildError),
    Parse(time::error::Parse),
    Decode(base64::DecodeError),
    GeoJson(Box<geojson::Error>),
    Blocking(actix_web::error::BlockingError),
    Matrix(String),
    Image(image::error::ImageError),
    Electrum(electrum_client::Error),
    Rustaticmap(rustaticmap::Error),
}

impl Error {
    /// True iff this is a SQLite `ConstraintViolation` whose message names
    /// `target` (e.g. `"user.npub"`). SQLite's UNIQUE failure message has the
    /// form `UNIQUE constraint failed: <table>.<col>`, so column-level
    /// matching is robust enough without parsing extended error codes.
    pub fn is_unique_violation_on(&self, target: &str) -> bool {
        matches!(
            self,
            Error::Rusqlite(rusqlite::Error::SqliteFailure(e, msg))
                if e.code == rusqlite::ErrorCode::ConstraintViolation
                    && msg.as_deref().is_some_and(|m| m.contains(target))
        )
    }

    /// True iff this is a duplicate username, either caught by the
    /// case-insensitive application guard (`Error::NameTaken`) or by the
    /// `user.name` UNIQUE constraint for an exact match.
    pub fn is_name_taken(&self) -> bool {
        matches!(self, Error::NameTaken) || self.is_unique_violation_on("user.name")
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Other(err) => write!(f, "{}", err),
            Error::NameTaken => write!(f, "username already taken"),
            Error::Parse(err) => write!(f, "{}", err),
            Error::Decode(err) => write!(f, "{}", err),
            Error::GeoJson(err) => write!(f, "{}", err),
            Error::IO(err) => err.fmt(f),
            Error::Rusqlite(err) => err.fmt(f),
            Error::Reqwest(err) => err.fmt(f),
            Error::SerdeJson(err) => err.fmt(f),
            Error::TimeFormat(err) => err.fmt(f),
            Error::DeadpoolPool(err) => err.fmt(f),
            Error::DeadpoolInteract(err) => err.fmt(f),
            Error::DeadpoolConfig(err) => err.fmt(f),
            Error::DeadpoolBuild(err) => err.fmt(f),
            Error::Blocking(err) => err.fmt(f),
            Error::Matrix(err) => write!(f, "{}", err),
            Error::Image(err) => err.fmt(f),
            Error::Electrum(err) => err.fmt(f),
            Error::Rustaticmap(err) => err.fmt(f),
        }
    }
}

impl From<&str> for Error {
    fn from(str: &str) -> Self {
        Error::Other(str.to_owned())
    }
}

impl From<String> for Error {
    fn from(str: String) -> Self {
        Error::Other(str)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::IO(error)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Rusqlite(error)
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Error::Reqwest(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Error::SerdeJson(error)
    }
}

impl From<time::error::Format> for Error {
    fn from(error: time::error::Format) -> Self {
        Error::TimeFormat(error)
    }
}

impl From<deadpool_sqlite::PoolError> for Error {
    fn from(error: deadpool_sqlite::PoolError) -> Self {
        Error::DeadpoolPool(error)
    }
}

impl From<deadpool_sqlite::InteractError> for Error {
    fn from(error: deadpool_sqlite::InteractError) -> Self {
        Error::DeadpoolInteract(error)
    }
}

// `deadpool_sqlite::ConfigError` is an alias for `Infallible`, so this
// conversion can never run. It still has to exist for `?` on
// `Config::builder(...)`'s result, but the body is unreachable by definition.
#[allow(unreachable_code)]
impl From<deadpool_sqlite::ConfigError> for Error {
    fn from(error: deadpool_sqlite::ConfigError) -> Self {
        Error::DeadpoolConfig(error)
    }
}

impl From<deadpool_sqlite::BuildError> for Error {
    fn from(error: deadpool_sqlite::BuildError) -> Self {
        Error::DeadpoolBuild(error)
    }
}

impl From<time::error::Parse> for Error {
    fn from(error: time::error::Parse) -> Self {
        Error::Parse(error)
    }
}

impl From<base64::DecodeError> for Error {
    fn from(error: base64::DecodeError) -> Self {
        Error::Decode(error)
    }
}

impl From<geojson::Error> for Error {
    fn from(error: geojson::Error) -> Self {
        Error::GeoJson(Box::new(error))
    }
}

impl From<actix_web::error::BlockingError> for Error {
    fn from(error: actix_web::error::BlockingError) -> Self {
        Error::Blocking(error)
    }
}

impl From<image::error::ImageError> for Error {
    fn from(error: image::error::ImageError) -> Self {
        Error::Image(error)
    }
}

impl From<electrum_client::Error> for Error {
    fn from(error: electrum_client::Error) -> Self {
        Error::Electrum(error)
    }
}

impl From<rustaticmap::Error> for Error {
    fn from(error: rustaticmap::Error) -> Self {
        Error::Rustaticmap(error)
    }
}

pub mod image;
pub mod log;
pub mod main;

use crate::Result;
use rusqlite::Connection;
use std::{
    fmt::{Display, Formatter},
    fs::create_dir_all,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Migration(pub i16, pub String);

impl Display for Migration {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "({}, {})",
            self.0,
            self.1
                .replace("\n", "")
                .replace("    ", "")
                .replace(";", "; "),
        )
    }
}

pub fn db_file_path(db_name: &str) -> Result<PathBuf> {
    #[allow(deprecated)]
    let data_dir = std::env::home_dir()
        .ok_or("home directory does not exist")?
        .join(".local/share/btcmap");
    if !data_dir.exists() {
        create_dir_all(&data_dir)?;
    }
    Ok(data_dir.join(db_name))
}

pub fn configure_connection(conn: &mut Connection) {
    // WAL + NORMAL combination provides good concurrency, good crash safety, decent performance and simple maintenance
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "synchronous", "NORMAL").unwrap();
    // Foreign keys force data integrity
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    // 5 seconds is a common default value in production systems
    // SQLite will make make multiple retries during that time window
    conn.pragma_update(None, "busy_timeout", 5000).unwrap();
}

/// Applies the database migrations on one connection before its pool exists.
///
/// Running them from the pool's `post_create` hook meant every new connection
/// tried to apply a pending migration. A slow migration (for example building
/// an index over the multi-gigabyte request log) then raced with every request:
/// other connections hit `busy_timeout`, panicked, and the server kept
/// accepting requests while the schema was still changing. Doing it here makes
/// startup wait for the schema instead, before the pool can hand out a
/// connection.
pub fn migrate(path: &Path, run_migrations: fn(&mut Connection) -> Result<()>) -> Result<()> {
    let mut conn = Connection::open(path)?;
    configure_connection(&mut conn);
    // A migration can legitimately take minutes on a production-sized
    // database. It runs before the pool exists, so no request is waiting on
    // it; give it a long window instead of the 5-second request timeout.
    conn.busy_timeout(Duration::from_secs(30 * 60))?;
    run_migrations(&mut conn)
}

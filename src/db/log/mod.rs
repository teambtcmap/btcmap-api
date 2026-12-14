pub mod request;
pub mod sync;

use super::Migration;
use crate::Result;
use deadpool_sqlite::{Config, Hook, Pool, Runtime};
use include_dir::include_dir;
use include_dir::Dir;
use rusqlite::Connection;
use std::sync::Arc;
use tracing::info;
use tracing::warn;

#[derive(Clone)]
pub struct LogPool(Arc<Pool>);

impl LogPool {
    pub fn new(pool: Pool) -> Self {
        Self(Arc::new(pool))
    }
}

impl std::ops::Deref for LogPool {
    type Target = Pool;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub fn pool() -> Result<LogPool> {
    let path = super::db_file_path("log.db")?;
    super::migrate(&path, run_migrations)?;
    let pool_size = std::thread::available_parallelism()
        .map(|n| n.get() * 2)
        .unwrap_or(8);
    let inner = Config::new(path)
        .builder(Runtime::Tokio1)?
        .max_size(pool_size)
        .post_create(Hook::Fn(Box::new(|conn, _| {
            let mut conn = conn.lock().unwrap();
            super::configure_connection(&mut conn);
            Ok(())
        })))
        .build()?;
    Ok(LogPool::new(inner))
}

static MIGRATIONS_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/src/db/log/migrations");

fn run_migrations(conn: &mut Connection) -> Result<()> {
    let migrations = get_migrations()?;
    info!(migrations = migrations.len(), "loaded log db migrations");

    let mut schema_ver: i16 =
        conn.query_row("SELECT user_version FROM pragma_user_version", [], |row| {
            row.get(0)
        })?;

    let pending_migrations: Vec<&Migration> =
        migrations.iter().filter(|it| it.0 > schema_ver).collect();

    if !pending_migrations.is_empty() {
        info!(
            pending_migrations = migrations.len(),
            "found pending log db migrations"
        );
    }

    for migration in pending_migrations {
        warn!(%migration, "applying pending log db migration");
        let tx = conn.transaction()?;
        tx.execute_batch(&migration.1)?;
        tx.execute_batch(&format!("PRAGMA user_version={}", migration.0))?;
        tx.commit()?;
        schema_ver = migration.0;
    }

    info!(schema_ver, "log db schema is up to date");

    Ok(())
}

fn get_migrations() -> Result<Vec<Migration>> {
    let mut index = 1;
    let mut res = vec![];

    loop {
        let file_name = format!("{index}.sql");
        let file = MIGRATIONS_DIR.get_file(&file_name);
        match file {
            Some(file) => {
                let sql = file.contents_utf8().ok_or_else(|| {
                    std::io::Error::other(format!("Can't read {file_name} in UTF-8"))
                })?;

                res.push(Migration(index, sql.to_string()));

                index += 1;
            }
            None => {
                break;
            }
        }
    }

    Ok(res)
}

#[cfg(test)]
pub mod test {
    use crate::db::log::run_migrations;
    use deadpool_sqlite::{Config, Hook, Runtime};
    use rusqlite::Connection;

    pub fn conn() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        super::super::configure_connection(&mut conn);
        run_migrations(&mut conn).unwrap();
        conn
    }

    pub fn pool() -> super::LogPool {
        let pool_size = std::thread::available_parallelism()
            .map(|n| n.get() * 2)
            .unwrap_or(8);
        let inner = Config::new(":memory:")
            .builder(Runtime::Tokio1)
            .unwrap()
            .max_size(pool_size)
            .post_create(Hook::Fn(Box::new(|conn, _| {
                let mut conn = conn.lock().unwrap();
                super::super::configure_connection(&mut conn);
                run_migrations(&mut conn).unwrap();
                Ok(())
            })))
            .build()
            .unwrap();
        super::LogPool::new(inner)
    }

    #[test]
    fn migrations() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn).unwrap()
    }

    #[test]
    fn migrate_runs_before_the_pool_is_built() {
        let path = std::env::temp_dir().join(format!(
            "btcmap-log-migrate-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        super::super::migrate(&path, run_migrations).unwrap();

        let conn = Connection::open(&path).unwrap();
        let version: i16 = conn
            .query_row("SELECT user_version FROM pragma_user_version", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(version as usize, super::get_migrations().unwrap().len());
        drop(conn);

        // Running it again must be a no-op, not a second attempt to apply the
        // already-current schema.
        super::super::migrate(&path, run_migrations).unwrap();

        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }
}

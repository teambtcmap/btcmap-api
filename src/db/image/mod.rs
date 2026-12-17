pub mod area;
pub mod og;
pub mod place;
pub mod user;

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
pub struct ImagePool(Arc<Pool>);

impl ImagePool {
    pub fn new(pool: Pool) -> Self {
        Self(Arc::new(pool))
    }
}

impl std::ops::Deref for ImagePool {
    type Target = Pool;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub fn pool() -> Result<ImagePool> {
    let path = super::db_file_path("image.db")?;
    super::migrate(&path, run_migrations)?;
    let pool_size = std::thread::available_parallelism()
        .map(|n| n.get() * 2)
        .unwrap_or(8);
    let config = Config::new(path)
        .builder(Runtime::Tokio1)?
        .max_size(pool_size)
        .post_create(Hook::Fn(Box::new(|conn, _| {
            let mut conn = conn.lock().unwrap();
            super::configure_connection(&mut conn);
            Ok(())
        })));
    let pool = config.build()?;
    Ok(ImagePool::new(pool))
}

static MIGRATIONS_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/src/db/image/migrations");

fn run_migrations(conn: &mut Connection) -> Result<()> {
    let migrations = get_migrations()?;
    info!(migrations = migrations.len(), "loaded image db migrations");

    let mut schema_ver: i16 =
        conn.query_row("SELECT user_version FROM pragma_user_version", [], |row| {
            row.get(0)
        })?;

    let pending_migrations: Vec<&Migration> =
        migrations.iter().filter(|it| it.0 > schema_ver).collect();

    if !pending_migrations.is_empty() {
        warn!(
            pending_migrations = migrations.len(),
            "found pending image db migrations",
        );
    }

    for migration in pending_migrations {
        warn!(%migration, "applying pending image db migration");
        let tx = conn.transaction()?;
        tx.execute_batch(&migration.1)?;
        tx.execute_batch(&format!("PRAGMA user_version={}", migration.0))?;
        tx.commit()?;
        schema_ver = migration.0;
    }

    info!(schema_ver, "image db schema is up to date");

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
                let sql = file
                    .contents_utf8()
                    .ok_or_else(|| std::io::Error::other(format!("failed to read {file_name}")))?;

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
    use rusqlite::Connection;

    pub fn conn() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        super::super::configure_connection(&mut conn);
        super::run_migrations(&mut conn).unwrap();
        conn
    }

    pub fn pool() -> super::ImagePool {
        use deadpool_sqlite::{Config, Hook, Runtime};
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
                super::run_migrations(&mut conn).unwrap();
                Ok(())
            })))
            .build()
            .unwrap();
        super::ImagePool::new(inner)
    }

    #[test]
    fn migrations() {
        let mut conn = Connection::open_in_memory().unwrap();
        super::run_migrations(&mut conn).unwrap()
    }
}

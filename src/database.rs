//! The PostgreSQL database, which the service prepares itself at every start:
//! it connects, creates the database if it is missing, and applies every
//! migration that has not run yet (DB-3).

use std::collections::HashSet;
use std::error::Error;
use std::fmt::{self, Display};
use std::time::Duration;

use form_urlencoded::Serializer;
use toasty::Db;
use toasty::migration::{MigrationFile, MigrationSet};
use toasty::schema::db::Migration;
use toasty_core::driver::{ConnectContext, Connection, Driver};
use toasty_driver_postgresql::PostgreSQL;
use tokio::time::timeout;
use tokio_postgres::error::SqlState;

use crate::config;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The database every PostgreSQL server has, used only to create our own.
const MAINTENANCE_DATABASE: &str = "postgres";

/// The migrations in `toasty/`, built into the program.
static MIGRATIONS: MigrationSet = toasty::embed_migrations!();

/// Why the database could not be used, ready to show to the operator.
#[derive(Debug)]
pub struct DatabaseError(String);

impl Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for DatabaseError {}

/// What went wrong, without the values involved.
///
/// PostgreSQL quotes stored values in the details of an error, which can be
/// message text or a token hash and must never reach the log (REL-6). The
/// details always follow on a new line.
pub fn reason(error: &toasty::Error) -> String {
    let text = error.to_string();
    text.lines().next().unwrap_or_default().to_owned()
}

/// Prepares the database and opens it. Call it once, at start.
pub async fn open(config: &config::Database) -> Result<Db, DatabaseError> {
    prepare(config, MIGRATIONS.migrations()).await
}

/// Does the work of [`open`] with the given migrations, oldest first.
pub async fn prepare(
    config: &config::Database,
    migrations: &[MigrationFile],
) -> Result<Db, DatabaseError> {
    let cannot_connect = |error: toasty::Error| {
        DatabaseError(format!(
            "Cannot connect to database `{}` on {}, port {}: {}",
            config.name,
            config.host,
            config.port,
            reason(&error)
        ))
    };

    let mut connection = match connect(config).await {
        Err(error) if has_code(&error, &SqlState::INVALID_CATALOG_NAME) => {
            create(config).await?;
            connect(config).await
        }
        result => result,
    }
    .map_err(cannot_connect)?;
    migrate(connection.as_mut(), &config.name, migrations).await?;

    Db::builder()
        .models(toasty::models!(crate::*))
        // Or everyone gets errors from old connections after the database has
        // restarted.
        .pool_pre_ping(true)
        .pool_create_timeout(Some(CONNECT_TIMEOUT))
        .build(driver(config, &config.name))
        .await
        .map_err(cannot_connect)
}

/// Describes how to reach a database on the configured server.
///
/// The result holds the password and shows it when debug-printed.
fn driver(config: &config::Database, database: &str) -> PostgreSQL {
    // As query parameters, all values are escaped the same way, and the host
    // can also be an IPv6 address or the folder of a Unix socket.
    let parameters = Serializer::new(String::new())
        .append_pair("host", &config.host)
        .append_pair("port", &config.port.to_string())
        .append_pair("user", &config.user)
        .append_pair("password", config.password.expose())
        .append_pair("dbname", database)
        .finish();
    PostgreSQL::new(format!("postgresql:///?{parameters}"))
        // The error quotes the URL, and the password with it.
        .unwrap_or_else(|_| panic!("a URL with escaped parameters is valid"))
}

async fn connect(config: &config::Database) -> toasty::Result<Box<dyn Connection>> {
    let driver = driver(config, &config.name);
    timeout(CONNECT_TIMEOUT, driver.connect(&ConnectContext::default()))
        .await
        .unwrap_or_else(|_| {
            let seconds = CONNECT_TIMEOUT.as_secs();
            Err(toasty::Error::from_args(format_args!(
                "no answer within {seconds} seconds"
            )))
        })
}

/// Whether PostgreSQL gave this code as the cause of an error.
pub fn has_code(error: &toasty::Error, code: &SqlState) -> bool {
    std::iter::successors(error.source(), |&error| error.source())
        .filter_map(|error| error.downcast_ref::<tokio_postgres::Error>())
        .any(|error| error.code() == Some(code))
}

async fn create(config: &config::Database) -> Result<(), DatabaseError> {
    let create = async {
        let mut maintenance = Db::builder()
            .max_pool_size(1)
            .pool_create_timeout(Some(CONNECT_TIMEOUT))
            .build(driver(config, MAINTENANCE_DATABASE))
            .await?;
        // Names cannot be sent as parameters, so quote this one.
        let name = config.name.replace('"', "\"\"");
        toasty::sql::statement(format!("CREATE DATABASE \"{name}\""))
            .exec(&mut maintenance)
            .await
    };
    create.await.map_err(|error| {
        DatabaseError(format!(
            "Database `{}` does not exist and cannot be created: {}. The first start needs an \
             account with the right to create databases",
            config.name,
            reason(&error)
        ))
    })?;
    tracing::info!("Created database `{}`", config.name);
    Ok(())
}

async fn migrate(
    connection: &mut dyn Connection,
    database: &str,
    migrations: &[MigrationFile],
) -> Result<(), DatabaseError> {
    let applied: HashSet<u64> = connection
        .applied_migrations()
        .await
        .map_err(|error| {
            DatabaseError(format!(
                "Cannot read which migrations database `{database}` has: {}",
                reason(&error)
            ))
        })?
        .iter()
        .map(|migration| migration.id())
        .collect();

    let known: HashSet<u64> = migrations.iter().map(MigrationFile::id).collect();
    if !applied.is_subset(&known) {
        return Err(DatabaseError(format!(
            "Database `{database}` is newer than this program, so nothing was changed. Start the \
             version that last used it, or a later one"
        )));
    }

    for migration in migrations {
        if applied.contains(&migration.id()) {
            continue;
        }
        // One transaction for each migration, including the note that it ran.
        let sql = Migration::new_sql(migration.sql().to_owned());
        connection
            .apply_migration(migration.id(), migration.name(), &sql)
            .await
            .map_err(|error| {
                DatabaseError(format!(
                    "Migration `{}` failed and was undone: {}",
                    migration.name(),
                    reason(&error)
                ))
            })?;
        tracing::info!("Applied migration `{}`", migration.name());
    }
    Ok(())
}

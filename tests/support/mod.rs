//! A temporary PostgreSQL server for tests. The first run downloads it.

use std::net::TcpListener;
use std::sync::{Arc, Weak};
use std::time::Duration;

use postgresql_embedded::{PostgreSQL, SettingsBuilder, V18};
use tokio::sync::Mutex;
use tokio_postgres::{Client, NoTls};

/// Has every symbol that means something in a URL.
pub const PASSWORD: &str = r#"hunter2 é%41:/?#[]@!$&()*+,;="\"#;

/// A port on this computer that nothing uses at the moment.
pub fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// An account that can create databases, and a database that does not exist yet.
pub struct TestDatabase {
    server: Arc<PostgreSQL>,
    /// Name of both the account and the database.
    pub name: String,
}

impl TestDatabase {
    pub async fn new(test: &str) -> Self {
        let database = Self {
            server: server().await,
            name: format!(r#"Lounge "{test}""#),
        };
        let create = format!("CREATE ROLE {} LOGIN CREATEDB", database.quoted_name());
        let sql = format!("{create} PASSWORD '{PASSWORD}'");
        let admin = database.admin("postgres").await;
        admin.batch_execute(&sql).await.unwrap();
        database
    }

    /// The name, ready to use in SQL.
    pub fn quoted_name(&self) -> String {
        format!("\"{}\"", self.name.replace('"', "\"\""))
    }

    /// The text of a config file that uses this database and a free port.
    pub fn config(&self) -> String {
        let port = self.server.settings().port;
        let name = &self.name;
        let server_port = free_port();
        format!(
            "server.address = '127.0.0.1'\nserver.port = {server_port}\n\
             database.port = {port}\ndatabase.name = '{name}'\ndatabase.user = '{name}'\n\
             database.password = '{PASSWORD}'\n"
        )
    }

    /// Connects to a database on the server with an account that may do anything.
    pub async fn admin(&self, database: &str) -> Client {
        let settings = self.server.settings();
        let (client, connection) = tokio_postgres::Config::new()
            .host(&settings.host)
            .port(settings.port)
            .user(&settings.username)
            .password(&settings.password)
            .dbname(database)
            .connect(NoTls)
            .await
            .unwrap();
        tokio::spawn(connection);
        client
    }
}

/// The server that all tests running at the moment share. It stops with the
/// last of them, because Rust never cleans up what a static owns.
async fn server() -> Arc<PostgreSQL> {
    static SHARED: Mutex<Weak<PostgreSQL>> = Mutex::const_new(Weak::new());

    let mut shared = SHARED.lock().await;
    if let Some(server) = shared.upgrade() {
        return server;
    }
    let settings = SettingsBuilder::new()
        .version(V18.clone())
        .timeout(Some(Duration::from_secs(60)))
        .build();
    let mut server = PostgreSQL::new(settings);
    server.setup().await.unwrap();
    server.start().await.unwrap();
    let server = Arc::new(server);
    *shared = Arc::downgrade(&server);
    server
}

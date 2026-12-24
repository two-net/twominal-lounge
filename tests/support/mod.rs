//! A temporary PostgreSQL server for tests. The first run downloads it.

use std::env;
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Weak};
use std::time::Duration;

use postgresql_embedded::{PostgreSQL, SettingsBuilder, V18};
use toasty::Db;
use tokio::sync::Mutex;
use tokio_postgres::{Client, NoTls};
use twominal_lounge::models::{Block, Message, Pet, PetKind, Recipient, Report, ReportReason};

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
        Self::on(server().await, test).await
    }

    /// The same, on a server that nothing else has used.
    #[allow(dead_code, reason = "not every test needs a server of its own")]
    pub async fn on_a_clean_server(test: &str) -> Self {
        Self::on(Arc::new(start_server().await), test).await
    }

    async fn on(server: Arc<PostgreSQL>, test: &str) -> Self {
        let database = Self {
            server,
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

    /// The text of a config file that uses this database and free ports.
    pub fn config(&self) -> String {
        let port = self.server.settings().port;
        let name = &self.name;
        let (server_port, voice_port) = (free_port(), free_port());
        format!(
            "server.address = '127.0.0.1'\nserver.port = {server_port}\n\
             voice.address = '127.0.0.1'\nvoice.port = {voice_port}\n\
             database.port = {port}\ndatabase.name = '{name}'\ndatabase.user = '{name}'\n\
             database.password = '{PASSWORD}'\n"
        )
    }

    /// Prepares a program to use PostgreSQL's own tools on this database, with
    /// an account that may do anything.
    #[allow(dead_code, reason = "not every test uses these tools")]
    pub fn command(&self, program: &str) -> Command {
        let settings = self.server.settings();
        let mut folders = vec![settings.binary_dir()];
        folders.extend(env::split_paths(&env::var_os("PATH").unwrap()));

        let mut command = Command::new(program);
        command
            .env("PATH", env::join_paths(folders).unwrap())
            .env("PGHOST", &settings.host)
            .env("PGPORT", settings.port.to_string())
            .env("PGUSER", &settings.username)
            .env("PGPASSWORD", &settings.password)
            .env("PGDATABASE", &self.name);
        command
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

/// Stores one of each thing that a user can leave behind, apart from sign-ins.
/// All but the pet are about the other user too.
#[allow(dead_code, reason = "not every test needs records")]
pub async fn add_records(db: &mut Db, user: u64, other: u64) {
    toasty::create!(Pet {
        owner_id: user,
        kind: PetKind::Cat,
        is_out: true,
    })
    .exec(db)
    .await
    .unwrap();
    toasty::create!(Message {
        sender_id: user,
        recipient: Recipient::User { id: other },
        text: "hello",
    })
    .exec(db)
    .await
    .unwrap();
    toasty::create!(Block {
        blocker_id: user,
        blocked_id: other,
    })
    .exec(db)
    .await
    .unwrap();
    toasty::create!(Report {
        reporter_id: user,
        reported_id: other,
        reason: ReportReason::Harassment,
    })
    .exec(db)
    .await
    .unwrap();
}

/// The server that all tests running at the moment share. It stops with the
/// last of them, because Rust never cleans up what a static owns.
async fn server() -> Arc<PostgreSQL> {
    static SHARED: Mutex<Weak<PostgreSQL>> = Mutex::const_new(Weak::new());

    let mut shared = SHARED.lock().await;
    if let Some(server) = shared.upgrade() {
        return server;
    }
    let server = Arc::new(start_server().await);
    *shared = Arc::downgrade(&server);
    server
}

async fn start_server() -> PostgreSQL {
    let settings = SettingsBuilder::new()
        .version(V18.clone())
        .timeout(Some(Duration::from_secs(60)))
        .build();
    let mut server = PostgreSQL::new(settings);
    server.setup().await.unwrap();
    server.start().await.unwrap();
    server
}

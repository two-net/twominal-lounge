//! Prepares real databases on a temporary PostgreSQL server.

mod support;

use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use support::TestDatabase;
use toasty::Db;
use toasty::migration::{History, MigrationFile, Snapshot};
use toasty::schema::diff::RenameHints;
use twominal_lounge::cleanup::remove_expired;
use twominal_lounge::config::{self, Config};
use twominal_lounge::database::{open, prepare, reason};
use twominal_lounge::health;
use twominal_lounge::models::{Block, Message, Pet, Recipient, Report, SignIn, User};

const FIRST: MigrationFile =
    MigrationFile::new(1, "0000_first.sql", "CREATE TABLE first (id BIGINT);");
const SECOND: MigrationFile =
    MigrationFile::new(2, "0001_second.sql", "CREATE TABLE second (id BIGINT);");
const FAILS_HALFWAY: MigrationFile = MigrationFile::new(
    2,
    "0001_fails_halfway.sql",
    "CREATE TABLE half (id BIGINT);\n\
     -- #[toasty::breakpoint]\n\
     ALTER TABLE first ADD COLUMN half BIGINT;\n\
     -- #[toasty::breakpoint]\n\
     CREATE TABLE first (id BIGINT);",
);

fn settings(database: &TestDatabase) -> config::Database {
    Config::parse(&database.config()).unwrap().database
}

/// Every column, index and applied migration in the database.
async fn contents(database: &TestDatabase) -> Vec<String> {
    let rows = database
        .admin(&database.name)
        .await
        .query(
            "SELECT concat_ws(' ', table_name, column_name, data_type, is_nullable) AS line
                FROM information_schema.columns WHERE table_schema = 'public'
             UNION ALL SELECT indexdef FROM pg_indexes WHERE schemaname = 'public'
             UNION ALL SELECT concat_ws(' ', id, name, applied_at) FROM __toasty_migrations
             ORDER BY line",
            &[],
        )
        .await
        .unwrap();
    rows.iter().map(|row| row.get(0)).collect()
}

async fn new_user(db: &mut Db, username: &str) -> toasty::Result<User> {
    toasty::create!(User {
        username: username,
        username_lower: username.to_lowercase(),
        password_hash: "hash",
        recovery_code_hash: "hash",
    })
    .exec(db)
    .await
}

#[tokio::test]
async fn the_first_start_creates_everything_and_the_next_changes_nothing() {
    let database = TestDatabase::new("first_start").await;
    open(&settings(&database)).await.unwrap();

    let created = contents(&database).await;
    for table in ["users", "sign_ins", "pets", "messages", "blocks", "reports"] {
        let column = format!("{table} ");
        assert!(
            created.iter().any(|line| line.starts_with(&column)),
            "{table}"
        );
    }

    open(&settings(&database)).await.unwrap();
    assert_eq!(contents(&database).await, created);
}

#[tokio::test]
async fn only_the_first_start_needs_the_right_to_create_databases() {
    let database = TestDatabase::new("create_right").await;
    let admin = database.admin("postgres").await;
    let account = database.quoted_name();
    let take_right = format!("ALTER ROLE {account} NOCREATEDB");
    let give_right = format!("ALTER ROLE {account} CREATEDB");

    admin.batch_execute(&take_right).await.unwrap();
    let error = open(&settings(&database)).await.unwrap_err().to_string();
    assert!(error.contains("permission denied"), "{error}");
    assert!(error.contains("right to create databases"), "{error}");

    admin.batch_execute(&give_right).await.unwrap();
    open(&settings(&database)).await.unwrap();
    admin.batch_execute(&take_right).await.unwrap();
    open(&settings(&database)).await.unwrap();
}

#[tokio::test]
async fn migrations_that_have_not_run_yet_are_applied_in_order() {
    let database = TestDatabase::new("in_order").await;
    let settings = settings(&database);
    // It fails unless the first one ran before it.
    let after_first = MigrationFile::new(3, "0002.sql", "ALTER TABLE first ADD COLUMN n BIGINT;");

    prepare(&settings, &[FIRST]).await.unwrap();
    prepare(&settings, &[FIRST, SECOND, after_first])
        .await
        .unwrap();

    let contents = contents(&database).await;
    assert!(
        contents.contains(&"first n bigint YES".to_owned()),
        "{contents:?}"
    );
    assert!(
        contents.contains(&"second id bigint YES".to_owned()),
        "{contents:?}"
    );
}

#[tokio::test]
async fn a_failed_migration_is_named_and_undone_as_a_whole() {
    let database = TestDatabase::new("fails_halfway").await;
    let settings = settings(&database);
    prepare(&settings, &[FIRST]).await.unwrap();
    let before = contents(&database).await;

    let result = prepare(&settings, &[FIRST, FAILS_HALFWAY]).await;

    let error = result.unwrap_err().to_string();
    assert!(error.contains("`0001_fails_halfway.sql` failed"), "{error}");
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(contents(&database).await, before);
}

#[tokio::test]
async fn an_older_program_stops_and_changes_nothing() {
    let database = TestDatabase::new("newer").await;
    let settings = settings(&database);
    prepare(&settings, &[FIRST, SECOND]).await.unwrap();
    let before = contents(&database).await;

    // The older program even has a migration of its own that never ran.
    let other = MigrationFile::new(3, "0001_other.sql", "CREATE TABLE other (id BIGINT);");
    let error = prepare(&settings, &[FIRST, other])
        .await
        .unwrap_err()
        .to_string();

    assert!(error.contains("newer than this program"), "{error}");
    assert_eq!(contents(&database).await, before);
}

/// Fails when a model was changed without generating the migration for it.
#[tokio::test]
async fn the_migrations_match_the_models() {
    let database = TestDatabase::new("models").await;
    let db = open(&settings(&database)).await.unwrap();

    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("toasty");
    let history = History::load(folder.join("history.toml")).unwrap();
    let latest = &history.entries().last().unwrap().snapshot_name;
    let snapshot = Snapshot::load(folder.join("snapshots").join(latest)).unwrap();

    // Migrations leave out the comments, as `toasty migrate generate` does.
    let mut models = db.schema().db.clone();
    for table in &mut models.tables {
        table.comment = None;
        for column in &mut table.columns {
            column.comment = None;
        }
    }
    let missing = toasty::migration::generate(
        db.capability(),
        &snapshot.schema,
        &models,
        &RenameHints::new(),
    );
    assert!(
        missing.is_none(),
        "run `toasty migrate generate`, which adds: {:#?}",
        missing.unwrap().migration
    );
}

#[tokio::test]
async fn no_table_is_partitioned() {
    let database = TestDatabase::new("partitions").await;
    open(&settings(&database)).await.unwrap();
    let admin = database.admin(&database.name).await;
    let partitioned = admin
        .query("SELECT 1 FROM pg_partitioned_table", &[])
        .await
        .unwrap();
    assert!(partitioned.is_empty());
}

#[tokio::test]
async fn usernames_are_unique_regardless_of_capitals() {
    let database = TestDatabase::new("usernames").await;
    let mut db = open(&settings(&database)).await.unwrap();

    let user = new_user(&mut db, "Two_Cats").await.unwrap();
    let error = new_user(&mut db, "two_cats").await.unwrap_err().to_string();

    assert_eq!(user.username, "Two_Cats");
    assert!(error.contains("index_users_by_username_lower"), "{error}");
}

/// The log only gets the reason, and must never hold what is stored (REL-6).
#[tokio::test]
async fn the_reason_for_an_error_leaves_out_the_values() {
    let database = TestDatabase::new("reason").await;
    let mut db = open(&settings(&database)).await.unwrap();
    let user = new_user(&mut db, "someone").await.unwrap();

    let mut sign_in = async || {
        toasty::create!(SignIn {
            user_id: user.id,
            token_hash: b"token".to_vec(),
            device_name: "laptop",
        })
        .exec(&mut db)
        .await
    };
    sign_in().await.unwrap();
    let error = sign_in().await.unwrap_err();

    let hash = "746f6b656e";
    assert!(error.to_string().contains(hash), "{error}");
    let reason = reason(&error);
    assert!(reason.contains("index_sign_ins_by_token_hash"), "{reason}");
    assert!(!reason.contains(hash), "{reason}");
}

#[tokio::test]
async fn the_check_tells_whether_the_database_answers_now() {
    let database = TestDatabase::new("health").await;
    let mut db = open(&settings(&database)).await.unwrap();
    assert_eq!(health::check(&mut db).await, Ok(()));

    let admin = database.admin("postgres").await;
    let name = database.quoted_name();
    let allow = async |allowed: bool| {
        let sql = format!("ALTER DATABASE {name} ALLOW_CONNECTIONS {allowed}");
        admin.batch_execute(&sql).await.unwrap();
    };
    // As when the database restarts. This waits until they are gone.
    let close_connections = async || {
        let sql = "SELECT pg_terminate_backend(pid, 5000) FROM pg_stat_activity WHERE datname = $1";
        let closed = admin.query(sql, &[&database.name]).await.unwrap();
        assert!(!closed.is_empty());
        assert!(closed.iter().all(|row| row.get(0)));
    };

    close_connections().await;
    assert_eq!(health::check(&mut db).await, Ok(()));

    allow(false).await;
    close_connections().await;
    let reason = health::check(&mut db).await.unwrap_err();
    assert!(reason.contains("not currently accepting"), "{reason}");

    allow(true).await;
    assert_eq!(health::check(&mut db).await, Ok(()));
}

#[tokio::test]
async fn the_clean_up_removes_only_what_has_expired() {
    let database = TestDatabase::new("clean_up").await;
    let mut db = open(&settings(&database)).await.unwrap();
    let user = new_user(&mut db, "someone").await.unwrap();

    let now = Timestamp::now();
    let days_ago = |days: i64| now - SignedDuration::from_hours(24 * days);
    let second = SignedDuration::from_secs(1);
    // Each kind has its own limit, so mixing them up would show.
    let (message_days, sign_in_days) = (10, 20);

    for (text, sent_at) in [
        ("expired", days_ago(10) - second),
        ("kept", days_ago(10) + second),
    ] {
        for recipient in [Recipient::Lounge, Recipient::User { id: user.id }] {
            toasty::create!(Message {
                sender_id: user.id,
                recipient: recipient,
                text: text,
                sent_at: sent_at,
            })
            .exec(&mut db)
            .await
            .unwrap();
        }
    }
    for (device, last_used_at) in [
        ("expired", days_ago(20) - second),
        ("kept", days_ago(20) + second),
    ] {
        toasty::create!(SignIn {
            user_id: user.id,
            token_hash: device.as_bytes().to_vec(),
            device_name: device,
            last_used_at: last_used_at,
        })
        .exec(&mut db)
        .await
        .unwrap();
    }
    toasty::create!(Report {
        reporter_id: user.id,
        reported_id: user.id,
        reason: "rude",
        message_text: "expired",
        reported_at: days_ago(100),
    })
    .exec(&mut db)
    .await
    .unwrap();

    remove_expired(&mut db, message_days, sign_in_days, now)
        .await
        .unwrap();

    let messages = Message::all().exec(&mut db).await.unwrap();
    let texts: Vec<_> = messages.iter().map(|message| &message.text).collect();
    assert_eq!(texts, ["kept", "kept"]);
    let sign_ins = SignIn::all().exec(&mut db).await.unwrap();
    let devices: Vec<_> = sign_ins
        .iter()
        .map(|sign_in| &sign_in.device_name)
        .collect();
    assert_eq!(devices, ["kept"]);
    let reports = Report::all().exec(&mut db).await.unwrap();
    assert_eq!(reports[0].message_text.as_deref(), Some("expired"));

    // The highest number of days that the config file accepts.
    remove_expired(&mut db, 1_000_000, 1_000_000, now)
        .await
        .unwrap();
    assert_eq!(Message::all().exec(&mut db).await.unwrap().len(), 2);
}

/// PostgreSQL does not link the tables, so this depends on the relations.
#[tokio::test]
async fn deleting_a_user_deletes_the_rows_linked_to_them() {
    let database = TestDatabase::new("delete_user").await;
    let mut db = open(&settings(&database)).await.unwrap();
    let leaver = new_user(&mut db, "leaver").await.unwrap();
    let stayer = new_user(&mut db, "stayer").await.unwrap();

    for (user, other) in [(leaver.id, stayer.id), (stayer.id, leaver.id)] {
        toasty::create!(SignIn {
            user_id: user,
            token_hash: user.to_be_bytes().to_vec(),
            device_name: "laptop",
        })
        .exec(&mut db)
        .await
        .unwrap();
        toasty::create!(Pet {
            owner_id: user,
            kind: "cat",
            is_out: true,
        })
        .exec(&mut db)
        .await
        .unwrap();
        toasty::create!(Message {
            sender_id: user,
            recipient: Recipient::User { id: other },
            text: "hello",
        })
        .exec(&mut db)
        .await
        .unwrap();
        toasty::create!(Block {
            blocker_id: user,
            blocked_id: other,
        })
        .exec(&mut db)
        .await
        .unwrap();
        toasty::create!(Report {
            reporter_id: user,
            reported_id: other,
            reason: "rude",
        })
        .exec(&mut db)
        .await
        .unwrap();
    }

    let leaver_id = leaver.id;
    leaver.delete().exec(&mut db).await.unwrap();

    let sign_ins = SignIn::all().exec(&mut db).await.unwrap();
    assert!(sign_ins.iter().map(|row| row.user_id).eq([stayer.id]));
    let pets = Pet::all().exec(&mut db).await.unwrap();
    assert!(pets.iter().map(|row| row.owner_id).eq([stayer.id]));
    assert!(Block::all().exec(&mut db).await.unwrap().is_empty());
    assert!(Report::all().exec(&mut db).await.unwrap().is_empty());
    // Still direct: it must never turn into a message for the whole lounge.
    let messages = Message::all().exec(&mut db).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].recipient, Recipient::User { id: leaver_id });
}

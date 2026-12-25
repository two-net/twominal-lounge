use std::error::Error;
use std::process::ExitCode;

use toasty::Db;
use tokio::net::TcpListener;
use tokio::sync::watch;
use twominal_lounge::admins::Admins;
use twominal_lounge::config::Config;
use twominal_lounge::database::reason;
use twominal_lounge::voice::Voice;
use twominal_lounge::web::{self, Port};
use twominal_lounge::{cleanup, database, health, log};

#[tokio::main]
async fn main() -> ExitCode {
    log::start();
    tracing::info!("Twominal Lounge {} is starting", env!("CARGO_PKG_VERSION"));
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("Twominal Lounge has stopped: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let (config, db, admins, listener, voice) = prepare().await?;
    tracing::info!("Twominal Lounge is ready");
    // The database has just answered.
    let (report, is_up) = watch::channel(true);
    let relay = voice.commands();
    // On its own, so that nothing else holds up the voices and videos.
    let voice = tokio::spawn(voice.run());
    tokio::select! {
        result = web::serve(listener, &config, db.clone(), admins, is_up, relay) => Ok(result?),
        // It never ends by itself.
        _ = voice => Err("voice does not work any more".into()),
        never = cleanup::run(db.clone(), &config) => never,
        never = health::run(db, report) => never,
    }
}

/// Everything that must succeed before users are let in.
async fn prepare() -> Result<(Config, Db, Admins, TcpListener, Voice), Box<dyn Error>> {
    let config = Config::load()?;
    let port = Port::reserve(&config.server)?;
    let voice = Voice::reserve(&config).await?;
    let db = database::open(&config.database).await?;
    let admins = Admins::find(&db, &config.admins).await;
    let admins =
        admins.map_err(|error| format!("Cannot look up the admins: {}", reason(&error)))?;
    let listener = port.open()?;
    voice.log_address();
    Ok((config, db, admins, listener, voice))
}

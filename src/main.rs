use std::error::Error;
use std::process::ExitCode;

use toasty::Db;
use tokio::net::TcpListener;
use tokio::sync::watch;
use twominal_lounge::config::Config;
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
    let (config, db, listener) = prepare().await?;
    tracing::info!("Twominal Lounge is ready");
    // The database has just answered.
    let (report, is_up) = watch::channel(true);
    tokio::select! {
        result = web::serve(listener, &config, db.clone(), is_up) => Ok(result?),
        never = cleanup::run(db.clone(), &config) => never,
        never = health::run(db, report) => never,
    }
}

/// Everything that must succeed before users are let in.
async fn prepare() -> Result<(Config, Db, TcpListener), Box<dyn Error>> {
    let config = Config::load()?;
    let port = Port::reserve(&config.server)?;
    let db = database::open(&config.database).await?;
    let listener = port.open()?;
    Ok((config, db, listener))
}

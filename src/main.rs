use std::error::Error;
use std::process::ExitCode;

use toasty::Db;
use tokio::net::TcpListener;
use twominal_lounge::config::Config;
use twominal_lounge::web::{self, Port};
use twominal_lounge::{cleanup, database};

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let (config, db, listener) = prepare().await?;
    println!("Twominal Lounge is ready");
    tokio::select! {
        result = web::serve(listener, &config) => Ok(result?),
        never = cleanup::run(db, &config) => never,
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

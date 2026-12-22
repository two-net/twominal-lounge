use std::error::Error;
use std::process::ExitCode;

use toasty::Db;
use twominal_lounge::config::Config;
use twominal_lounge::{cleanup, database};

#[tokio::main]
async fn main() -> ExitCode {
    match prepare().await {
        Ok((config, db)) => {
            println!("Twominal Lounge is ready");
            cleanup::run(db, &config).await
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Everything that must succeed before users are let in.
async fn prepare() -> Result<(Config, Db), Box<dyn Error>> {
    let config = Config::load()?;
    let db = database::open(&config.database).await?;
    Ok((config, db))
}

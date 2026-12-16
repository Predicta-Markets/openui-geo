use clap::Parser;
use geo_server::cli::{Cli, Command};
use geo_server::config::Config;
use geo_server::db;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("geo-server: {e}");
            return ExitCode::from(2);
        }
    };
    match run(cli.command, config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("geo-server: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Command, config: Config) -> Result<(), String> {
    match command {
        Command::Migrate => {
            let pool = db::connect(&config.database_url)
                .await
                .map_err(|e| format!("cannot connect to the database: {e}"))?;
            db::migrate(&pool).await.map_err(|e| {
                format!("migration failed (the role must be able to CREATE EXTENSION postgis): {e}")
            })?;
            println!("migrations applied");
            Ok(())
        }
        Command::Serve => {
            geo_server::telemetry::init();
            geo_server::serve(config).await
        }
    }
}

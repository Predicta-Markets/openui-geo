use clap::Parser;
use geo_server::cli::{Cli, Command};
use geo_server::config::Config;
use geo_server::db;
use geo_server::openapi::ApiDoc;
use std::process::ExitCode;
use utoipa::OpenApi;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    // Before Config::from_env(): the document is built from code, so printing it needs no
    // database, token, bind address or secret (docs/openapi.json is generated this way).
    if let Command::Openapi = cli.command {
        return match serde_json::to_string_pretty(&ApiDoc::openapi()) {
            Ok(text) => {
                println!("{text}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("geo-server: cannot render the OpenAPI document: {e}");
                ExitCode::FAILURE
            }
        };
    }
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
        Command::BackfillBoundaryGeometry => geo_server::backfill::run(config).await,
        Command::Openapi => unreachable!("handled before the config is loaded"),
    }
}

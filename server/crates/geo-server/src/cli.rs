use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "geo-server", version, about = "openui-geo server")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Apply database migrations (needs a role that may create the postgis extension).
    Migrate,
    /// Run the HTTP server.
    Serve,
    /// Print the OpenAPI document that GET /openapi.json serves. Needs no config or database.
    Openapi,
    /// Build the joinable geometry copy for boundaries registered before it existed, from their
    /// zones file. Run where `serve` runs, with the same config.
    BackfillBoundaryGeometry,
}

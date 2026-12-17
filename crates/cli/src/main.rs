//! Cobalt command-line server entry point.

use anyhow::Result;
use clap::Parser;

mod app;
mod server;

#[tokio::main]
async fn main() -> Result<()> {
    let args = app::Args::parse();
    app::run(args).await
}

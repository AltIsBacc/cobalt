//! CLI startup flow: argument parsing, world menu and world actions.

use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use inquire::InquireError;
use tracing::{error, info};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

use crate::server;

const NEW_WORLD: &str = "n. New World";
const DELETE_WORLD: &str = "d. Delete World";

#[derive(Debug, Parser)]
pub struct Args {
    #[arg(short, long, default_value_t = 7777)]
    pub port: u16,

    #[arg(long)]
    pub engine_core: Option<usize>,
}

#[derive(Debug, Clone)]
enum WorldAction {
    Select { name: String, path: String },
    Create,
    Delete,
}

pub async fn run(args: Args) -> Result<()> {
    let _guard = init_tracing();
    let listen = SocketAddr::from(([0, 0, 0, 0], args.port));
    let mut worlds = vec![
        "/data/data/com.termux/files/home/Programs/TShock/Data/worlds/joaquinvincentdeveyra.wld".to_owned()
    ];

    let console = loop {
        print!("\x1B[2J\x1B[1H");

        match prompt_world_menu(&worlds) {
            Ok(WorldAction::Select { name, path }) => {
                info!(%name, "loading world context");
                match server::new(path, listen, args.engine_core).await {
                    Ok(console) => break console,
                    Err(error) => {
                        error!(%error, "failed to instantiate game world server");
                        thread::sleep(Duration::from_secs(2));
                    }
                }
            }
            Ok(WorldAction::Create) => {
                match prompt_create_world() {
                    Ok(new_name) => {
                        info!(%new_name, "generating world architecture files");
                        worlds.push(format!("{new_name}.wld"));
                    }
                    Err(InquireError::OperationInterrupted) => continue,
                    Err(error) => return Err(error.into()),
                }
                thread::sleep(Duration::from_secs(1));
            }
            Ok(WorldAction::Delete) => {
                println!("Deletion menu logic goes here...");
                thread::sleep(Duration::from_secs(1));
            }
            Err(InquireError::OperationInterrupted) => {
                println!("\nExiting...");
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        }
    };

    console.start().await?;
    Ok(())
}

fn prompt_world_menu(existing_worlds: &[String]) -> Result<WorldAction, InquireError> {
    println!("Cobalt - Server Console");
    println!("============================\n");

    let mut options = existing_worlds.to_vec();
    options.push(NEW_WORLD.to_owned());
    options.push(DELETE_WORLD.to_owned());

    let selection = inquire::Select::new("Choose a world or action:", options).prompt()?;

    match selection.as_str() {
        NEW_WORLD => Ok(WorldAction::Create),
        DELETE_WORLD => Ok(WorldAction::Delete),
        _ => {
            let name = Path::new(&selection)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("Cobalt World")
                .to_owned();

            Ok(WorldAction::Select { name, path: selection })
        }
    }
}

fn prompt_create_world() -> Result<String, InquireError> {
    inquire::Text::new("Enter new world name:").prompt()
}

fn init_tracing() -> WorkerGuard {
    let (writer, guard) = tracing_appender::non_blocking(io::stderr());
    let filter =
        EnvFilter::builder().with_default_directive(LevelFilter::DEBUG.into()).from_env_lossy();
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_target(false)
        .init();
    guard
}

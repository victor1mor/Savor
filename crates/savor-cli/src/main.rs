#![deny(unsafe_code)]

//! Executável CLI principal do Savor.

use clap::Parser;

pub mod cli;
pub mod commands;
pub mod exit_codes;
pub mod json_out;

use crate::cli::{Cli, Commands};

#[tokio::main]
async fn main() {
    let args = Cli::parse();

    match args.command {
        Commands::Download {
            urls,
            output,
            format,
            cookies,
            live_duration,
            concurrency,
        } => {
            commands::download::execute(
                urls,
                output,
                format,
                cookies,
                live_duration,
                concurrency,
                args.json,
                args.dry_run,
            )
            .await;
        }
        Commands::Inspect { url } => {
            commands::inspect::execute(url, args.json).await;
        }
        Commands::Formats { url } => {
            commands::formats::execute(url, args.json).await;
        }
        Commands::Queue { action } => {
            commands::queue::execute(action, args.json).await;
        }
        Commands::Auth { action } => {
            commands::auth::execute(action, args.json).await;
        }
        Commands::Config { action } => {
            commands::config::execute(action, args.json).await;
        }
        Commands::Extractor { action } => {
            commands::extractor::execute(action, args.json).await;
        }
        Commands::Db { action } => {
            commands::db::execute(action, args.json).await;
        }
        Commands::Doctor => {
            commands::doctor::execute(args.json).await;
        }
        Commands::Daemon { action } => {
            commands::daemon::execute(action, args.json).await;
        }
        Commands::Completion { shell } => {
            if let Err(err) = commands::completion::execute(shell) {
                exit_codes::exit_with_error(exit_codes::STORAGE_ERROR, &err.to_string());
            }
        }
    }

    std::process::exit(exit_codes::SUCCESS);
}

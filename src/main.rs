mod appid;
mod cli;
mod commands;
mod error;
mod exit_code;
mod output;
mod process_control;
mod sgdb;
mod shortcuts;
mod steam;
mod vdf;

use clap::Parser;

use cli::{Cli, Command};
use error::AppError;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    let result = steam::resolve(cli.steam_dir.as_deref()).and_then(|install| match &cli.command {
        Command::Add(args) => commands::add(args, cli.dry_run, &install),
        Command::Remove(args) => commands::remove(args, cli.dry_run, &install),
    });

    match result {
        Ok(output) => {
            output.print(cli.json);
            std::process::exit(exit_code::ExitCode::Success.code());
        }
        Err(err) => {
            report_error(&err, cli.json);
            std::process::exit(err.exit_code().code());
        }
    }
}

fn report_error(err: &AppError, json: bool) {
    if json {
        let payload = serde_json::json!({ "status": "error", "message": err.to_string() });
        eprintln!("{}", serde_json::to_string_pretty(&payload).unwrap());
    } else {
        eprintln!("error: {err}");
    }
}

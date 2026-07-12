mod appid;
mod backup;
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
use output::Output;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let result = run(&cli).await;

    match result {
        Ok(output) => {
            output.print(cli.json);
            std::process::exit(exit_code::ExitCode::Success.code());
        }
        Err(AppError::AmbiguousTarget(candidates)) => {
            // Always JSON, regardless of --json: this is the fail-safe
            // non-interactive default the map's Notes call for.
            let payload = serde_json::json!({ "status": "ambiguous", "candidates": candidates });
            println!("{}", serde_json::to_string_pretty(&payload).unwrap());
            std::process::exit(exit_code::ExitCode::TargetNotFound.code());
        }
        Err(err) => {
            report_error(&err, cli.json);
            std::process::exit(err.exit_code().code());
        }
    }
}

async fn run(cli: &Cli) -> Result<Output, AppError> {
    let install = steam::resolve(cli.steam_dir.as_deref())?;

    // Test-only seam: never touch a real Steam process. Without this,
    // black-box tests would hit the real `is_running()` check -- which,
    // on a machine that actually has Steam open, is a live footgun (see
    // FakeSteamNotRunning's doc comment). Not a documented/public flag.
    let process: Box<dyn process_control::SteamProcessControl> =
        if std::env::var_os("COAL_TEST_FAKE_STEAM_NOT_RUNNING").is_some() {
            Box::new(process_control::FakeSteamNotRunning)
        } else {
            Box::new(process_control::RealProcessControl)
        };

    match &cli.command {
        Command::Add(args) => {
            let api_key = args.sgdb_key.clone().ok_or_else(|| {
                AppError::Unexpected(
                    "SteamGridDB API key required (--sgdb-key or STEAMGRIDDB_API_KEY)".into(),
                )
            })?;
            // Test-only seam: point at a mock SteamGridDB server instead
            // of the real API, so black-box integration tests can drive
            // the compiled binary end-to-end without real network
            // access. Not a documented/public flag on purpose.
            let client = match std::env::var("COAL_SGDB_BASE_URL") {
                Ok(base_url) => sgdb::Client::with_base_url(api_key, base_url),
                Err(_) => sgdb::Client::new(api_key),
            };
            commands::add(args, cli.dry_run, &install, process.as_ref(), &client).await
        }
        Command::Remove(args) => {
            commands::remove(args, cli.dry_run, &install, process.as_ref()).await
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

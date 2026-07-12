use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "coal",
    version,
    about = "Headlessly manage a single non-Steam shortcut, artwork included."
)]
pub struct Cli {
    /// Emit machine-parseable JSON instead of human-readable text.
    #[arg(long, global = true)]
    pub json: bool,

    /// Preview mutations without writing shortcuts.vdf.
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Override the auto-detected Steam installation directory.
    #[arg(long, global = true, value_name = "PATH")]
    pub steam_dir: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Add (or update) a shortcut for a single executable.
    Add(AddArgs),
    /// Remove an existing shortcut.
    Remove(RemoveArgs),
}

#[derive(Debug, Parser)]
pub struct AddArgs {
    /// Path to the target executable.
    pub exe: PathBuf,

    /// Override title (defaults to the exe's filename).
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,

    /// Custom launch options passed to the executable.
    #[arg(long, value_name = "OPTIONS")]
    pub launch_options: Option<String>,

    /// Comma-separated custom tags to apply to the shortcut.
    #[arg(long, value_name = "TAGS", value_delimiter = ',')]
    pub tags: Vec<String>,

    /// SteamGridDB API key (falls back to STEAMGRIDDB_API_KEY).
    #[arg(long, env = "STEAMGRIDDB_API_KEY", value_name = "KEY")]
    pub sgdb_key: Option<String>,

    /// Explicit SteamGridDB game ID; skips search when set.
    #[arg(long, value_name = "ID")]
    pub sgdb_id: Option<u64>,

    /// Gracefully shut down Steam if running, write, then restart it.
    #[arg(long)]
    pub restart: bool,
}

#[derive(Debug, Parser)]
#[command(group(clap::ArgGroup::new("target").required(true).args(["name", "appid"])))]
pub struct RemoveArgs {
    /// Name of the shortcut to remove.
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,

    /// App ID of the shortcut to remove.
    #[arg(long, value_name = "ID")]
    pub appid: Option<u32>,

    /// Gracefully shut down Steam if running, write, then restart it.
    #[arg(long)]
    pub restart: bool,
}

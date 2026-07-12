use serde::Serialize;

/// Result payload for a successful `add` or `remove` run.
///
/// Printed as pretty JSON with `--json`, or as a one-line human summary
/// otherwise. Fields stay optional so `add` and `remove` can share the
/// shape without forcing irrelevant nulls into human output.
#[derive(Debug, Serialize)]
pub struct Output {
    pub action: &'static str,
    /// "success" | "dry-run"
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appid: Option<u32>,
    pub dry_run: bool,
    pub steam_users: Vec<String>,
    /// `shortcuts.vdf` paths written (or that would be written, on a dry run).
    pub shortcuts_written: Vec<String>,
    /// Artwork file paths written (add) or filenames (dry run add) —
    /// always empty for `remove`, which deletes rather than writes.
    pub artwork_written: Vec<String>,
}

impl Output {
    pub fn print(&self, json: bool) {
        if json {
            match serde_json::to_string_pretty(self) {
                Ok(s) => println!("{s}"),
                Err(e) => eprintln!("failed to serialize output: {e}"),
            }
            return;
        }

        let mut line = format!("{}: {}", self.action, self.status);
        if let Some(name) = &self.name {
            line.push_str(&format!(" name={name}"));
        }
        if let Some(appid) = self.appid {
            line.push_str(&format!(" appid={appid}"));
        }
        if !self.steam_users.is_empty() {
            line.push_str(&format!(" users={}", self.steam_users.join(",")));
        }
        if !self.shortcuts_written.is_empty() {
            line.push_str(&format!(" shortcuts={}", self.shortcuts_written.len()));
        }
        if !self.artwork_written.is_empty() {
            line.push_str(&format!(" artwork={}", self.artwork_written.len()));
        }
        println!("{line}");
    }
}

//! Black-box, end-to-end tests for the compiled `coal` binary. Steam
//! installs are simulated with tempdirs passed via `--steam-dir`;
//! SteamGridDB is simulated with a local `wiremock` server pointed at
//! via the `COAL_SGDB_BASE_URL` test-only env var main.rs reads. See
//! Ticket 7 on the map.
//!
//! **Every invocation goes through `coal()`, which always sets
//! `COAL_TEST_FAKE_STEAM_NOT_RUNNING`.** This is not optional: the
//! machine this suite was developed on has a real Steam client
//! actually running (confirmed via `tasklist`), so without this seam
//! these tests would either spuriously fail against the real
//! "Steam is running" gate, or — worse — a test that added `--restart`
//! to get past that gate would have genuinely shut down and relaunched
//! the developer's real Steam session. Never call
//! `Command::new(env!("CARGO_BIN_EXE_coal"))` directly in this file.

use std::path::Path;
use std::process::Command;

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn coal() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_coal"));
    cmd.env("COAL_TEST_FAKE_STEAM_NOT_RUNNING", "1");
    cmd
}

fn steam_dir() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("userdata/1/config")).unwrap();
    tmp
}

fn write_exe(dir: &Path, filename: &str) -> std::path::PathBuf {
    let exe = dir.join(filename);
    std::fs::write(&exe, b"not a real binary").unwrap();
    exe
}

/// A SteamGridDB mock with exactly one candidate for `term`, one grid
/// asset, one hero asset, and empty logos/icons.
async fn mock_sgdb_single_match(term: &str, game_id: u64) -> MockServer {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(format!("/search/autocomplete/{term}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": [{"id": game_id, "name": "My Game"}]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("/grids/game/{game_id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": [{"id": 1, "score": 10, "url": format!("{}/grid.png", server.uri()), "mime": "image/png"}]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("/heroes/game/{game_id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": [{"id": 2, "score": 5, "url": format!("{}/hero.png", server.uri()), "mime": "image/png"}]
        })))
        .mount(&server)
        .await;

    for kind in ["logos", "icons"] {
        Mock::given(method("GET"))
            .and(path(format!("/{kind}/game/{game_id}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"success": true, "data": []})),
            )
            .mount(&server)
            .await;
    }

    Mock::given(method("GET"))
        .and(path("/grid.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1u8; 16]))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/hero.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![2u8; 16]))
        .mount(&server)
        .await;

    server
}

async fn mock_sgdb_search(term: &str, candidates: &[(u64, &str)]) -> MockServer {
    let server = MockServer::start().await;
    let data: Vec<_> = candidates
        .iter()
        .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
        .collect();

    Mock::given(method("GET"))
        .and(path(format!("/search/autocomplete/{term}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": data
        })))
        .mount(&server)
        .await;

    server
}

#[tokio::test]
async fn add_writes_shortcut_and_downloads_artwork() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_single_match("mygame", 42).await;

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
            "--json",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let shortcuts_path = dir.path().join("userdata/1/config/shortcuts.vdf");
    let bytes = std::fs::read(&shortcuts_path).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("mygame"));

    let grid_dir = dir.path().join("userdata/1/config/grid");
    let written: Vec<_> = std::fs::read_dir(&grid_dir).unwrap().collect();
    assert_eq!(written.len(), 2, "expected grid + hero artwork files");

    let stdout: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stdout["status"], "success");
    assert_eq!(stdout["shortcuts_written"].as_array().unwrap().len(), 1);
    assert_eq!(stdout["artwork_written"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn add_reports_a_warning_when_one_asset_fails_to_download() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = MockServer::start().await;
    let game_id = 42u64;

    Mock::given(method("GET"))
        .and(path("/search/autocomplete/mygame"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": [{"id": game_id, "name": "My Game"}]
        })))
        .mount(&server)
        .await;

    // Grid asset URL is broken (500) -- the shortcut should still be
    // written, but the failure must surface as a warning.
    Mock::given(method("GET"))
        .and(path(format!("/grids/game/{game_id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": [{"id": 1, "score": 10, "url": format!("{}/broken.png", server.uri()), "mime": "image/png"}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/broken.png"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("/heroes/game/{game_id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": [{"id": 2, "score": 5, "url": format!("{}/hero.png", server.uri()), "mime": "image/png"}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/hero.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![2u8; 16]))
        .mount(&server)
        .await;
    for kind in ["logos", "icons"] {
        Mock::given(method("GET"))
            .and(path(format!("/{kind}/game/{game_id}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"success": true, "data": []})),
            )
            .mount(&server)
            .await;
    }

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
            "--json",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "a single failed asset must not fail the whole add; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stdout["status"], "success");
    assert_eq!(
        stdout["artwork_written"].as_array().unwrap().len(),
        1,
        "only the hero asset should have been saved"
    );
    assert_eq!(stdout["warnings"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn add_dry_run_writes_nothing() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_single_match("mygame", 42).await;

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
            "--dry-run",
            "--json",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!dir.path().join("userdata/1/config/shortcuts.vdf").exists());

    let stdout: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stdout["status"], "dry-run");
    assert_eq!(stdout["artwork_written"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn add_with_ambiguous_search_prints_json_candidates_and_exits_2() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_search("mygame", &[(1, "My Game"), (2, "My Game Remastered")]).await;

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stdout: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stdout["status"], "ambiguous");
    assert_eq!(stdout["candidates"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn add_with_no_search_matches_exits_2() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_search("mygame", &[]).await;

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn add_missing_exe_exits_2() {
    let dir = steam_dir();

    let output = coal()
        .args([
            "add",
            dir.path().join("nonexistent.exe").to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn add_missing_sgdb_key_exits_1() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");

    let output = coal()
        .env_remove("STEAMGRIDDB_API_KEY")
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn add_nonexistent_steam_dir_exits_3() {
    let dir = tempfile::tempdir().unwrap();
    let exe = write_exe(dir.path(), "mygame.exe");

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().join("not-steam").to_str().unwrap(),
            "--sgdb-key",
            "test-key",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(3));
}

#[tokio::test]
async fn remove_deletes_shortcut_and_artwork_previously_added() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_single_match("mygame", 42).await;

    let add_output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();
    assert!(add_output.status.success());

    let remove_output = coal()
        .args([
            "remove",
            "--name",
            "mygame",
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();

    assert!(
        remove_output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&remove_output.stderr)
    );

    let shortcuts_path = dir.path().join("userdata/1/config/shortcuts.vdf");
    let bytes = std::fs::read(&shortcuts_path).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("mygame"));

    let grid_dir = dir.path().join("userdata/1/config/grid");
    let remaining: Vec<_> = std::fs::read_dir(&grid_dir).unwrap().collect();
    assert!(remaining.is_empty(), "artwork files should be cleaned up");
}

#[test]
fn remove_requires_name_or_appid() {
    let dir = steam_dir();

    let output = coal()
        .args(["remove", "--steam-dir", dir.path().to_str().unwrap()])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn remove_no_matching_shortcut_exits_2() {
    let dir = steam_dir();

    let output = coal()
        .args([
            "remove",
            "--appid",
            "999",
            "--steam-dir",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
}

#[tokio::test]
async fn add_writes_a_rolling_bak_of_shortcuts_vdf() {
    // Pre-populate shortcuts.vdf with a *valid* (parseable) sentinel so
    // the backup captures *this* state, not whatever the tool just
    // wrote. (Garbage bytes would be rejected by the VDF parser before
    // backup ever runs, masking the real failure mode we're testing.)
    //
    // 13 bytes — what `ShortcutsFile::empty()` serialises to: outer
    // TYPE_OBJECT, key "shortcuts", inner TYPE_OBJECT (no fields), and
    // the two trailing TYPE_END bytes our writer emits.
    const EMPTY_VDF: &[u8] = &[
        0x00, b's', b'h', b'o', b'r', b't', b'c', b'u', b't', b's', 0x00, 0x08, 0x08,
    ];

    let dir = steam_dir();
    let config_dir = dir.path().join("userdata").join("1").join("config");
    let shortcuts_path = config_dir.join("shortcuts.vdf");
    let backup_path = config_dir.join("shortcuts.vdf.bak");
    std::fs::write(&shortcuts_path, EMPTY_VDF).unwrap();

    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_single_match("mygame", 42).await;

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
            "--json",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert_eq!(
        std::fs::read(&backup_path).unwrap(),
        EMPTY_VDF,
        ".bak must capture the pre-mutation bytes, not the post-write bytes"
    );
    let live_bytes = std::fs::read(&shortcuts_path).unwrap();
    assert_ne!(
        live_bytes, EMPTY_VDF,
        "the live file should have moved past the empty sentinel"
    );
    assert!(
        String::from_utf8_lossy(&live_bytes).contains("mygame"),
        "the live file should now contain the new shortcut"
    );

    let stdout: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        stdout["backups_written"].as_array().unwrap()[0],
        backup_path.display().to_string()
    );
}

#[tokio::test]
async fn add_then_remove_leaves_bak_with_pre_remove_contents() {
    let dir = steam_dir();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_single_match("mygame", 42).await;
    let config_dir = dir.path().join("userdata").join("1").join("config");
    let shortcuts_path = config_dir.join("shortcuts.vdf");
    let backup_path = config_dir.join("shortcuts.vdf.bak");

    let add_output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();
    assert!(add_output.status.success());
    // Snapshot the post-add content -- this is what the *remove*-time
    // backup must preserve.
    let post_add_bytes = std::fs::read(&shortcuts_path).unwrap();

    let remove_output = coal()
        .args([
            "remove",
            "--name",
            "mygame",
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        remove_output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&remove_output.stderr)
    );

    assert_eq!(
        std::fs::read(&backup_path).unwrap(),
        post_add_bytes,
        "after remove, .bak must contain the pre-remove (== post-add) bytes"
    );

    let stdout: serde_json::Value = serde_json::from_slice(&remove_output.stdout).unwrap();
    assert_eq!(
        stdout["backups_written"].as_array().unwrap()[0],
        backup_path.display().to_string()
    );
}

#[tokio::test]
async fn dry_run_does_not_create_a_backup() {
    let dir = steam_dir();
    let shortcuts_path = dir.path().join("userdata/1/config/shortcuts.vdf");
    std::fs::write(&shortcuts_path, b"PRE-DRYRUN").unwrap();
    let exe = write_exe(dir.path(), "mygame.exe");
    let server = mock_sgdb_single_match("mygame", 42).await;

    let output = coal()
        .args([
            "add",
            exe.to_str().unwrap(),
            "--steam-dir",
            dir.path().to_str().unwrap(),
            "--sgdb-key",
            "test-key",
            "--dry-run",
            "--json",
        ])
        .env("COAL_SGDB_BASE_URL", server.uri())
        .output()
        .unwrap();
    assert!(output.status.success());

    let backup = dir.path().join("userdata/1/config/shortcuts.vdf.bak");
    assert!(
        !backup.exists(),
        "dry-run must not produce a .bak (it wrote nothing, so there's nothing to roll back to)"
    );
    assert_eq!(
        std::fs::read(&shortcuts_path).unwrap(),
        b"PRE-DRYRUN",
        "the live file must be untouched on dry-run"
    );
}

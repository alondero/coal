use std::process::Command;

fn coal() -> Command {
    Command::new(env!("CARGO_BIN_EXE_coal"))
}

#[test]
fn add_json_dry_run_exits_success_and_emits_json() {
    let output = coal()
        .args(["add", "some/path/game.exe", "--json", "--dry-run"])
        .output()
        .expect("failed to run coal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&stdout).expect("valid JSON");
    assert_eq!(parsed["action"], "add");
    assert_eq!(parsed["name"], "game");
    assert_eq!(parsed["dry_run"], true);
}

#[test]
fn add_name_override_takes_precedence_over_exe_stem() {
    let output = coal()
        .args(["add", "game.exe", "--name", "My Game", "--json"])
        .output()
        .expect("failed to run coal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&stdout).expect("valid JSON");
    assert_eq!(parsed["name"], "My Game");
}

#[test]
fn remove_requires_name_or_appid() {
    let output = coal()
        .args(["remove"])
        .output()
        .expect("failed to run coal");

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn remove_by_appid_exits_success() {
    let output = coal()
        .args(["remove", "--appid", "42", "--json"])
        .output()
        .expect("failed to run coal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&stdout).expect("valid JSON");
    assert_eq!(parsed["action"], "remove");
    assert_eq!(parsed["appid"], 42);
}

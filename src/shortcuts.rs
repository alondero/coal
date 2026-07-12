//! Shortcuts-specific upsert/remove logic layered on the generic
//! [`crate::vdf`] tree. See Ticket 3 on the map.
//!
//! Field lookups are case-insensitive (real `shortcuts.vdf` files use
//! all-lowercase keys like `appid`/`appname`/`exe`; we haven't verified
//! against a real Steam-written sample, so tolerate either casing rather
//! than assuming one). Fields we create use the exact casing named in
//! the ticket (`IsHidden`, `AllowDesktopConfig`, `AllowOverlay`,
//! `openvr`, `LastPlayTime`, `tags`) since that's the closest thing to
//! a spec we have; Steam has been observed to accept either.
//!
//! `exe`/`name`/`launch_options` are taken verbatim from the caller —
//! any Steam-specific quoting/escaping of the exe path is Ticket 4's
//! concern (App-ID & Artwork Naming Logic), not this ticket's.

use crate::error::AppError;
use crate::vdf::{self, Value};

const SHORTCUTS_KEY: &str = "shortcuts";
const FIELD_APPID: &str = "appid";
const FIELD_APPNAME: &str = "appname";
const FIELD_EXE: &str = "exe";
const FIELD_LAUNCH_OPTIONS: &str = "launchoptions";

pub struct ShortcutsFile {
    root: Value,
}

impl ShortcutsFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, AppError> {
        let root = vdf::parse(bytes)
            .map_err(|e| AppError::Unexpected(format!("invalid shortcuts.vdf: {e}")))?;
        Ok(Self { root })
    }

    pub fn empty() -> Self {
        Self {
            root: Value::Object(vec![(SHORTCUTS_KEY.to_string(), Value::Object(Vec::new()))]),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        vdf::to_bytes(&self.root)
    }

    pub fn find_appids(&self) -> Vec<u32> {
        self.shortcuts()
            .iter()
            .filter_map(|(_, v)| field_appid(v))
            .collect()
    }

    /// The `appid` of the entry with this exact `appname`, if any.
    pub fn find_appid_by_name(&self, name: &str) -> Option<u32> {
        self.shortcuts()
            .iter()
            .find(|(_, v)| field_string(v, FIELD_APPNAME).is_some_and(|n| n == name))
            .and_then(|(_, v)| field_appid(v))
    }

    /// Insert a new shortcut for `appid`, or update `exe`/`appname`/
    /// `launchoptions`/`tags` on the existing entry (leaving every other
    /// field untouched) if one already matches `appid`. `tags`, when
    /// given, replaces the entry's `tags` object entirely.
    pub fn upsert(
        &mut self,
        appid: u32,
        exe: &str,
        name: &str,
        launch_options: Option<&str>,
        tags: &[String],
    ) {
        let entries = self.shortcuts_mut();
        if let Some((_, entry)) = entries
            .iter_mut()
            .find(|(_, v)| field_appid(v) == Some(appid))
        {
            set_string_field(entry, FIELD_EXE, exe);
            set_string_field(entry, FIELD_APPNAME, name);
            if let Some(opts) = launch_options {
                set_string_field(entry, FIELD_LAUNCH_OPTIONS, opts);
            }
            if !tags.is_empty() {
                set_tags_field(entry, tags);
            }
            return;
        }

        let index = entries.len().to_string();
        let mut shortcut = new_shortcut(appid, exe, name, launch_options);
        if !tags.is_empty() {
            set_tags_field(&mut shortcut, tags);
        }
        entries.push((index, shortcut));
    }

    /// Remove the entry matching `appid`. Returns whether anything was removed.
    pub fn remove_by_appid(&mut self, appid: u32) -> bool {
        self.remove_where(|v| field_appid(v) == Some(appid))
    }

    /// Remove the entry matching `appname` (case-sensitive, exact match).
    /// Returns whether anything was removed.
    pub fn remove_by_name(&mut self, name: &str) -> bool {
        self.remove_where(|v| field_string(v, FIELD_APPNAME).is_some_and(|n| n == name))
    }

    fn remove_where(&mut self, matches: impl Fn(&Value) -> bool) -> bool {
        let entries = self.shortcuts_mut();
        let before = entries.len();
        entries.retain(|(_, v)| !matches(v));
        let removed = entries.len() != before;
        if removed {
            reindex(entries);
        }
        removed
    }

    fn shortcuts(&self) -> &[(String, Value)] {
        let Value::Object(root_fields) = &self.root else {
            unreachable!("root is always constructed as an Object");
        };
        match root_fields
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(SHORTCUTS_KEY))
        {
            Some((_, Value::Object(entries))) => entries,
            _ => &[],
        }
    }

    /// Mutable handle to the `shortcuts` entry list, creating it (or
    /// replacing it, if a foreign file has it as a non-object) as needed.
    fn shortcuts_mut(&mut self) -> &mut Vec<(String, Value)> {
        let Value::Object(root_fields) = &mut self.root else {
            unreachable!("root is always constructed as an Object");
        };

        let pos = match root_fields
            .iter()
            .position(|(k, _)| k.eq_ignore_ascii_case(SHORTCUTS_KEY))
        {
            Some(pos) => pos,
            None => {
                root_fields.push((SHORTCUTS_KEY.to_string(), Value::Object(Vec::new())));
                root_fields.len() - 1
            }
        };

        if !matches!(root_fields[pos].1, Value::Object(_)) {
            root_fields[pos].1 = Value::Object(Vec::new());
        }

        match &mut root_fields[pos].1 {
            Value::Object(entries) => entries,
            _ => unreachable!(),
        }
    }
}

fn reindex(entries: &mut [(String, Value)]) {
    for (i, (key, _)) in entries.iter_mut().enumerate() {
        *key = i.to_string();
    }
}

fn field_appid(entry: &Value) -> Option<u32> {
    let Value::Object(fields) = entry else {
        return None;
    };
    fields
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(FIELD_APPID))
        .and_then(|(_, v)| match v {
            Value::Int32(i) => Some(*i as u32),
            _ => None,
        })
}

fn field_string<'a>(entry: &'a Value, key: &str) -> Option<&'a str> {
    let Value::Object(fields) = entry else {
        return None;
    };
    fields
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| match v {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        })
}

fn set_string_field(entry: &mut Value, key: &str, value: &str) {
    let Value::Object(fields) = entry else {
        return;
    };
    if let Some((_, v)) = fields.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
        *v = Value::Str(value.to_string());
    } else {
        fields.push((key.to_string(), Value::Str(value.to_string())));
    }
}

/// Replace the entry's `tags` object with an index-keyed list of
/// strings (`{"0": "Action", "1": "Indie", ...}`), Steam's convention.
fn set_tags_field(entry: &mut Value, tags: &[String]) {
    let Value::Object(fields) = entry else {
        return;
    };
    let tags_value = Value::Object(
        tags.iter()
            .enumerate()
            .map(|(i, t)| (i.to_string(), Value::Str(t.clone())))
            .collect(),
    );
    if let Some((_, v)) = fields
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case("tags"))
    {
        *v = tags_value;
    } else {
        fields.push(("tags".to_string(), tags_value));
    }
}

fn new_shortcut(appid: u32, exe: &str, name: &str, launch_options: Option<&str>) -> Value {
    Value::Object(vec![
        (FIELD_APPID.into(), Value::Int32(appid as i32)),
        (FIELD_APPNAME.into(), Value::Str(name.to_string())),
        (FIELD_EXE.into(), Value::Str(exe.to_string())),
        ("StartDir".into(), Value::Str(String::new())),
        ("icon".into(), Value::Str(String::new())),
        ("ShortcutPath".into(), Value::Str(String::new())),
        (
            FIELD_LAUNCH_OPTIONS.into(),
            Value::Str(launch_options.unwrap_or_default().to_string()),
        ),
        ("IsHidden".into(), Value::Int32(0)),
        ("AllowDesktopConfig".into(), Value::Int32(1)),
        ("AllowOverlay".into(), Value::Int32(1)),
        ("openvr".into(), Value::Int32(0)),
        ("Devkit".into(), Value::Int32(0)),
        ("DevkitGameID".into(), Value::Str(String::new())),
        ("DevkitOverrideAppID".into(), Value::Int32(0)),
        ("LastPlayTime".into(), Value::Int32(0)),
        ("tags".into(), Value::Object(Vec::new())),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut_names(file: &ShortcutsFile) -> Vec<&str> {
        file.shortcuts()
            .iter()
            .map(|(_, v)| field_string(v, FIELD_APPNAME).unwrap())
            .collect()
    }

    #[test]
    fn upsert_appends_new_entry_with_sequential_index() {
        let mut file = ShortcutsFile::empty();
        file.upsert(111, "/games/a.exe", "Game A", None, &[]);
        file.upsert(222, "/games/b.exe", "Game B", Some("--fullscreen"), &[]);

        assert_eq!(shortcut_names(&file), vec!["Game A", "Game B"]);
        assert_eq!(file.find_appids(), vec![111, 222]);
    }

    #[test]
    fn upsert_updates_matching_appid_in_place_and_preserves_other_fields() {
        let mut file = ShortcutsFile::empty();
        file.upsert(111, "/games/a.exe", "Game A", None, &[]);

        // Simulate a user-set field we must not clobber.
        let entries = file.shortcuts_mut();
        if let Value::Object(fields) = &mut entries[0].1 {
            fields.iter_mut().find(|(k, _)| k == "IsHidden").unwrap().1 = Value::Int32(1);
        }

        file.upsert(
            111,
            "/games/a-renamed.exe",
            "Game A Renamed",
            Some("--windowed"),
            &[],
        );

        assert_eq!(shortcut_names(&file), vec!["Game A Renamed"]);
        let entries = file.shortcuts_mut();
        let Value::Object(fields) = &entries[0].1 else {
            unreachable!()
        };
        assert_eq!(
            fields.iter().find(|(k, _)| k == "exe").unwrap().1,
            Value::Str("/games/a-renamed.exe".into())
        );
        assert_eq!(
            fields.iter().find(|(k, _)| k == "IsHidden").unwrap().1,
            Value::Int32(1),
            "unrelated field must survive an upsert"
        );
    }

    #[test]
    fn remove_by_appid_deletes_and_reindexes() {
        let mut file = ShortcutsFile::empty();
        file.upsert(111, "/a.exe", "A", None, &[]);
        file.upsert(222, "/b.exe", "B", None, &[]);
        file.upsert(333, "/c.exe", "C", None, &[]);

        assert!(file.remove_by_appid(222));
        assert_eq!(shortcut_names(&file), vec!["A", "C"]);

        let keys: Vec<&str> = file.shortcuts().iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, vec!["0", "1"], "remaining entries must be reindexed");
    }

    #[test]
    fn remove_by_name_deletes_matching_entry() {
        let mut file = ShortcutsFile::empty();
        file.upsert(111, "/a.exe", "A", None, &[]);

        assert!(file.remove_by_name("A"));
        assert!(shortcut_names(&file).is_empty());
    }

    #[test]
    fn remove_missing_target_returns_false() {
        let mut file = ShortcutsFile::empty();
        assert!(!file.remove_by_appid(999));
        assert!(!file.remove_by_name("nope"));
    }

    #[test]
    fn round_trips_through_bytes() {
        let mut file = ShortcutsFile::empty();
        file.upsert(111, "/a.exe", "A", Some("--x"), &[]);

        let bytes = file.to_bytes();
        let reloaded = ShortcutsFile::parse(&bytes).unwrap();

        assert_eq!(shortcut_names(&reloaded), vec!["A"]);
        assert_eq!(reloaded.find_appids(), vec![111]);
    }

    #[test]
    fn parsing_a_foreign_file_without_shortcuts_key_is_treated_as_empty() {
        let bytes = vdf::to_bytes(&Value::Object(vec![("other".into(), Value::Int32(1))]));
        let mut file = ShortcutsFile::parse(&bytes).unwrap();

        assert!(file.find_appids().is_empty());
        file.upsert(1, "/a.exe", "A", None, &[]);
        assert_eq!(file.find_appids(), vec![1]);
    }

    #[test]
    fn upsert_sets_tags_as_an_index_keyed_object() {
        let mut file = ShortcutsFile::empty();
        let tags = vec!["Action".to_string(), "Indie".to_string()];
        file.upsert(1, "/a.exe", "A", None, &tags);

        let entries = file.shortcuts_mut();
        let Value::Object(fields) = &entries[0].1 else {
            unreachable!()
        };
        let Value::Object(tag_fields) = &fields.iter().find(|(k, _)| k == "tags").unwrap().1 else {
            unreachable!()
        };
        assert_eq!(
            tag_fields,
            &vec![
                ("0".to_string(), Value::Str("Action".to_string())),
                ("1".to_string(), Value::Str("Indie".to_string())),
            ]
        );
    }

    #[test]
    fn find_appid_by_name_looks_up_across_entries() {
        let mut file = ShortcutsFile::empty();
        file.upsert(111, "/a.exe", "A", None, &[]);
        file.upsert(222, "/b.exe", "B", None, &[]);

        assert_eq!(file.find_appid_by_name("B"), Some(222));
        assert_eq!(file.find_appid_by_name("nope"), None);
    }
}

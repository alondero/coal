//! Deterministic Steam App-ID derivation and the artwork filenames
//! Steam matches by App-ID in `userdata/<userid>/config/grid/`. See
//! Ticket 4 on the map for the formula this was scoped against.
//!
//! `exe` and `appname` are hashed exactly as given — Steam actually
//! hashes the `Exe` field's stored value, which by convention is
//! wrapped in double quotes (e.g. `"\"C:\\Games\\game.exe\""`). Whether
//! to quote is a shortcuts.vdf-writing decision, not this module's, so
//! [`quote_exe`] is offered as a helper but callers choose whether to
//! use it.

use std::path::Path;

/// `CRC32_IEEE(exe + appname) | 0x80000000`. `exe` and `appname` are
/// concatenated directly, exe first, with no separator.
pub fn appid_32(exe: &str, appname: &str) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(exe.as_bytes());
    hasher.update(appname.as_bytes());
    hasher.finalize() | 0x8000_0000
}

/// `(appid_32 << 32) | 0x02000000` — the ID grid artwork filenames key off.
pub fn appid_64(appid_32: u32) -> u64 {
    ((appid_32 as u64) << 32) | 0x0200_0000
}

/// Wrap an exe path the way Steam conventionally stores it in the `Exe`
/// field: double-quoted, forward slashes untouched. Not applying this
/// (or applying some other convention) changes the resulting App-ID,
/// since the App-ID hashes the stored string verbatim.
pub fn quote_exe(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkKind {
    /// Library grid (landscape), `<appid_64>.<ext>`.
    Grid,
    /// Library grid (portrait), `<appid_64>p.<ext>`.
    GridPortrait,
    /// Library hero/banner, `<appid_64>_hero.<ext>`.
    Hero,
    /// Library logo, `<appid_64>_logo.<ext>`.
    Logo,
    /// Icon, `<appid_64>_icon.<ext>`.
    Icon,
}

/// Filename (no directory) Steam expects under `.../config/grid/` for
/// `kind` artwork of the shortcut identified by `appid_64`.
pub fn artwork_filename(appid_64: u64, kind: ArtworkKind, ext: &str) -> String {
    let suffix = match kind {
        ArtworkKind::Grid => "",
        ArtworkKind::GridPortrait => "p",
        ArtworkKind::Hero => "_hero",
        ArtworkKind::Logo => "_logo",
        ArtworkKind::Icon => "_icon",
    };
    format!("{appid_64}{suffix}.{ext}")
}

/// The `<appid_64>.ico` alternative icon filename Steam also recognizes.
pub fn icon_ico_filename(appid_64: u64) -> String {
    format!("{appid_64}.ico")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_standard_ieee_802_3_check_value() {
        // The canonical CRC-32/ISO-HDLC ("IEEE 802.3") check value for
        // the ASCII string "123456789" — validates the underlying CRC32
        // primitive matches the algorithm the ticket specifies before
        // trusting the appid formula built on top of it.
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(b"123456789");
        assert_eq!(hasher.finalize(), 0xCBF4_3926);
    }

    #[test]
    fn appid_32_always_has_the_high_bit_set() {
        let id = appid_32("/games/a.exe", "Game A");
        assert_eq!(id & 0x8000_0000, 0x8000_0000);
    }

    #[test]
    fn appid_32_is_deterministic_and_input_sensitive() {
        let a = appid_32("/games/a.exe", "Game A");
        let a_again = appid_32("/games/a.exe", "Game A");
        let b = appid_32("/games/b.exe", "Game B");

        assert_eq!(a, a_again);
        assert_ne!(a, b);
    }

    #[test]
    fn appid_64_encodes_appid_32_in_the_high_bits_and_the_grid_marker_in_the_low_bits() {
        let a32 = appid_32("/games/a.exe", "Game A");
        let a64 = appid_64(a32);

        assert_eq!((a64 >> 32) as u32, a32);
        assert_eq!(a64 & 0xFFFF_FFFF, 0x0200_0000);
    }

    #[test]
    fn quote_exe_wraps_in_double_quotes() {
        assert_eq!(quote_exe(Path::new("/games/a.exe")), "\"/games/a.exe\"");
    }

    #[test]
    fn artwork_filenames_match_the_ticket_s_naming_scheme() {
        let id = appid_64(appid_32("/games/a.exe", "Game A"));

        assert_eq!(
            artwork_filename(id, ArtworkKind::Grid, "png"),
            format!("{id}.png")
        );
        assert_eq!(
            artwork_filename(id, ArtworkKind::GridPortrait, "png"),
            format!("{id}p.png")
        );
        assert_eq!(
            artwork_filename(id, ArtworkKind::Hero, "png"),
            format!("{id}_hero.png")
        );
        assert_eq!(
            artwork_filename(id, ArtworkKind::Logo, "png"),
            format!("{id}_logo.png")
        );
        assert_eq!(
            artwork_filename(id, ArtworkKind::Icon, "png"),
            format!("{id}_icon.png")
        );
        assert_eq!(icon_ico_filename(id), format!("{id}.ico"));
    }
}

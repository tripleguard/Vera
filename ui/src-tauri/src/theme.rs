use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};
use tauri::window::Color;

// Both the webview and native window use the same immutable, bundled catalog.
// The IPC input is only a key: arbitrary colors and unknown names are not accepted.
pub(super) fn background(id: &str) -> Option<Color> {
    #[derive(Deserialize)]
    struct Seed<'a> { bg: &'a str }

    static TABLE: OnceLock<HashMap<&'static str, Seed<'static>>> = OnceLock::new();
    let table = TABLE.get_or_init(|| serde_json::from_str(include_str!("../../src/services/themeCatalog.json"))
        .expect("bundled theme catalog"));
    let hex = table.get(id)?.bg.strip_prefix('#')?;
    if hex.len() != 6 { return None; }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    Some(Color((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_opaque_themes_are_accepted() {
        for (id, rgb) in [("obsidian", [24,24,24]), ("lagoon", [234,246,243]), ("inkwell", [23,25,35])] {
            let Color(r,g,b,a) = background(id).unwrap();
            assert_eq!(([r,g,b], a), (rgb,255));
        }
        for id in ["", "UNKNOWN", "#ff00ff", "__proto__"] {
            assert!(background(id).is_none());
        }
    }
}

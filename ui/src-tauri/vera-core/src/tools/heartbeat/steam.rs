//! Windows Steam shortcuts use .url, not .lnk. Read only the exact shortcut
//! requested by name. Never pass an Internet Shortcut file, shell arguments,
//! arbitrary URLs or its metadata to Windows: accept only a numeric Steam game ID.
use crate::tools::{
    local_path::{local_path, pin_file},
    open_path::windows_open,
    ToolResult,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

fn game_url(bytes: &[u8]) -> Option<String> {
    if bytes.len() > 8192 {
        return None;
    }
    let s = if let Some(b) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let units: Vec<_> = b
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16(&units).ok()?
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let mut section = false;
    let mut url = None;
    for line in s.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            section = line.eq_ignore_ascii_case("[InternetShortcut]");
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !section || !key.eq_ignore_ascii_case("URL") {
            continue;
        }
        let tail = value.trim().strip_prefix("steam://rungameid/")?;
        if url.is_some()
            || tail.len() > 10
            || tail.is_empty()
            || !tail.chars().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let id: u32 = tail.parse().ok()?;
        if id == 0 {
            return None;
        }
        url = Some(format!("steam://rungameid/{id}"));
    }
    url
}
pub(super) fn open_shortcut(app: &str, profile: &Path, fixture: bool) -> Option<ToolResult> {
    if !(1..=64).contains(&app.chars().count())
        || !app
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '+' | '_'))
    {
        return None;
    }
    let roots: Vec<PathBuf> = if cfg!(feature = "web-fixtures") && fixture {
        vec![profile.join("fixture-apps")]
    } else {
        ["USERPROFILE", "PUBLIC", "OneDrive"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|p| PathBuf::from(p).join("Desktop"))
            .collect()
    };
    for root in roots {
        let path = root.join(format!("{app}.url"));
        let Some(p) = path.to_str() else { continue };
        let Some(normalized) = local_path(p) else {
            continue;
        };
        let Ok(file) = pin_file(&normalized) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file.take(8193).read_to_end(&mut bytes).is_err() {
            continue;
        }
        let Some(url) = game_url(&bytes) else {
            continue;
        };
        if cfg!(feature = "web-fixtures") && fixture {
            return Some(ToolResult::ok(format!(
                "Fixture: Steam launch request for {app} ({url})."
            )));
        }
        return Some(match windows_open(&url) {
            Ok(()) => ToolResult::ok(format!("Steam: {app}.")),
            Err(error) => error,
        });
    }
    None
}
#[cfg(test)]
mod tests {
    #[test]
    fn only_numeric_steam_targets() {
        for text in [
            "https://example.org",
            "file:///c:/foo",
            "steam://run/1//-x",
            "steam://rungameid/1?launch",
            "steam://rungameid/0",
            "steam://rungameid/1\nURL=steam://rungameid/2",
        ] {
            assert!(super::game_url(format!("[InternetShortcut]\nURL={text}").as_bytes()).is_none())
        }
        assert_eq!(
            super::game_url(b"[InternetShortcut]\r\nURL=steam://rungameid/570\r\nIconFile=unused")
                .as_deref(),
            Some("steam://rungameid/570")
        );
    }
}

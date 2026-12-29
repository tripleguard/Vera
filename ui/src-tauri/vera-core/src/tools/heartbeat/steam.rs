//! Windows Steam shortcuts use .url, not .lnk. Decode only a verified shortcut
//! requested by name. Never pass an Internet Shortcut file, shell arguments,
//! arbitrary URLs or its metadata to Windows: accept only a numeric Steam game ID.
pub(crate) fn game_url(bytes: &[u8]) -> Option<String> {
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

//! Read Windows' declared media playback state, never audio samples or metadata.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Music,
    Other,
    Unknown,
}

// GSMTC's PlaybackType is a declaration by the app, NOT a media-content
// classifier. In practice Telegram voice notes and browser videos can report
// Music, so even Music must come from a known dedicated music player.
// Generic browser AUMIDs do not identify their web site; fail closed instead of
// reading titles, tracks, tabs, URLs, history, audio or user metadata.
fn dedicated_music_app(source: &str) -> bool {
    let source = source.to_ascii_lowercase();
    let app = source.rsplit(['\\', '/']).next().unwrap_or(&source);
    matches!(app,
        "spotify.exe" | "spotify" |
        "yandexmusic.exe" | "yandex-music.exe" | "yandexmusic" | "yandex.music" |
        "ru.yandex.music" | "com.yandex.music" | "com.squirrel.yandexmusic.yandexmusic" |
        "com.squirrel.yandex-music.yandex-music" |
        "applemusic.exe" | "applemusic" |
        "foobar2000.exe" | "foobar2000" | "aimp.exe" | "aimp" |
        "deezer.exe" | "deezer" | "tidal.exe" | "tidal" | "amazon music.exe" | "amazonmusic.exe"
    ) || app.starts_with("spotifyab.spotifymusic_") ||
        app.starts_with("appleinc.applemusicwin_")
}

fn is_music(source: &str, playing: bool, kind: Kind) -> bool {
    playing && kind != Kind::Other && dedicated_music_app(source)
}
#[cfg(windows)]
pub fn playing() -> bool {
    use windows::{
        Media::{
            Control::{GlobalSystemMediaTransportControlsSessionManager as Manager,
                GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status},
            MediaPlaybackType,
        },
        Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    };

    // A rapid hide/show or renderer reload must not accumulate overlapping OS requests.
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) { return false; }
    struct QueryGuard;
    impl Drop for QueryGuard {
        fn drop(&mut self) { BUSY.store(false, Ordering::Release); }
    }
    let _query = QueryGuard;
    // Called exclusively on a blocking worker, never the UI's STA.
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() { return false; }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) { unsafe { RoUninitialize() }; }
    }
    let _apartment = Apartment;
    let Ok(manager) = Manager::RequestAsync().and_then(|op| op.join()) else { return false; };
    let Ok(sessions) = manager.GetSessions() else { return false; };
    let Ok(count) = sessions.Size() else { return false; };
    (0..count).any(|i| {
        let Ok(session) = sessions.GetAt(i) else { return false; };
        let Ok(info) = session.GetPlaybackInfo() else { return false; };
        if info.PlaybackStatus().ok() != Some(Status::Playing) { return false; }
        let Ok(source) = session.SourceAppUserModelId() else { return false; };
        let kind = match info.PlaybackType().and_then(|reference| reference.Value()) {
            Ok(MediaPlaybackType::Music) => Kind::Music,
            Ok(MediaPlaybackType::Unknown) | Err(_) => Kind::Unknown,
            Ok(_) => Kind::Other,
        };
        is_music(&source.to_string_lossy(), true, kind)
    })
}

#[cfg(not(windows))]
pub fn playing() -> bool { false }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_dedicated_playing_music_apps_are_music() {
        for app in [
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            "C:\\Program Files\\Spotify\\Spotify.exe", "Spotify",
            "YandexMusic.exe", "Yandex.Music", "ru.yandex.music",
            "com.squirrel.yandexmusic.YandexMusic",
            "AppleInc.AppleMusicWin_test!App", "AIMP.exe", "foobar2000.exe",
            "Deezer.exe", "TIDAL.exe", "Amazon Music.exe",
        ] {
            assert!(is_music(app, true, Kind::Music), "{app}");
            assert!(is_music(app, true, Kind::Unknown), "{app}");
            assert!(!is_music(app, false, Kind::Music), "{app}");
            assert!(!is_music(app, false, Kind::Unknown), "{app}");
            assert!(!is_music(app, true, Kind::Other), "{app}");
        }
    }

    #[test]
    fn telegram_voice_notes_and_browser_series_can_never_start_dance() {
        // Real installed Telegram and Spotify AUMIDs were confirmed via
        // Get-StartApps; also cover desktop paths, browser and generic media.
        for app in [
            "Telegram.TelegramDesktop", "TelegramDesktop.exe", "Telegram.exe",
            "C:\\Users\\someone\\Telegram Desktop\\Telegram.exe",
            "TelegramMessengerLLP.TelegramDesktop_test!App",
            "MSEdge", "msedge.exe", "Chrome", "chrome.exe", "Mozilla.Firefox",
            "firefox.exe", "Opera.exe", "YandexBrowser", "browser.exe",
            "Discord.exe", "WhatsApp.exe", "Microsoft.ZuneMusic_test!App",
            "VLC.exe", "game.exe", "C:\\Program Files\\Vera\\vera.exe",
            "ru.agentvera.desktop", "",
        ] {
            for kind in [Kind::Music, Kind::Unknown, Kind::Other] {
                assert!(!is_music(app, true, kind), "{app}");
                assert!(!is_music(app, false, kind), "{app}");
            }
        }
        let sessions = [
            ("Telegram.TelegramDesktop", true, Kind::Music),
            ("MSEdge", true, Kind::Music),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", false, Kind::Music),
        ];
        assert!(!sessions.iter().any(|&(app, playing, kind)| is_music(app, playing, kind)));
        assert!(!std::iter::empty::<(&str, bool, Kind)>().any(|(s,p,k)| is_music(s,p,k)));
    }
}

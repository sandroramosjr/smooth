//! Fork-specific matching from active media sessions (SMTC) to the best open window,
//! installed app (e.g. when minimized to the system tray), or running tray icon.
use crate::tasks::to_show;

/// An open window considered when bringing the current media player to the front.
#[derive(Clone, Copy, Debug)]
pub struct MediaWin<'a> {
    pub hwnd: isize,
    pub task: &'a str,
    pub aumid: &'a str,
    pub exe: &'a str,
    pub title: &'a str,
}

/// An installed app considered when the media player has no visible window (e.g. minimized to tray).
#[derive(Clone, Copy, Debug)]
pub struct MediaApp<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub target: &'a str,
}

/// A notification-area icon considered when a tray-minimized player is not in the Start menu app list.
#[derive(Clone, Copy, Debug)]
pub struct MediaTray<'a> {
    pub exe: &'a str,
    pub tip: &'a str,
}

fn file_name(s: &str) -> &str {
    s.rsplit(['\\', '/']).next().unwrap_or(s)
}

fn strip_exe(s: &str) -> &str {
    match s.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => s,
    }
}

fn matches_exe_name(source: &str, exe: &str) -> bool {
    if source.is_empty() || exe.is_empty() {
        return false;
    }
    if exe.eq_ignore_ascii_case(source) {
        return true;
    }
    let exe_file = file_name(exe);
    let exe_stem = strip_exe(exe_file);
    let src_file = file_name(source);
    let src_stem = strip_exe(src_file);
    let edge = exe_stem.eq_ignore_ascii_case("msedge") && source.to_ascii_lowercase().starts_with("microsoft.microsoftedge");
    exe_file.eq_ignore_ascii_case(source) || (!src_stem.is_empty() && exe_stem.eq_ignore_ascii_case(src_stem)) || edge
}

fn same_aumid_family(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let sub = |long: &str, short: &str| long.len() > short.len() && long.get(..short.len()).is_some_and(|p| p.eq_ignore_ascii_case(short)) && matches!(long.as_bytes()[short.len()], b'.' | b'_');
    let family = a.split_once('!').is_some_and(|(af, _)| b.split_once('!').is_some_and(|(bf, _)| af.eq_ignore_ascii_case(bf)));
    sub(a, b) || sub(b, a) || family
}

fn matches_media_source(source: &str, target_exe: &str, w: &MediaWin) -> Option<i32> {
    if source.is_empty() {
        return None;
    }
    if w.aumid.eq_ignore_ascii_case(source) || w.task.eq_ignore_ascii_case(source) {
        return Some(20);
    }
    if same_aumid_family(w.aumid, source) {
        return Some(10);
    }
    if !target_exe.is_empty() && !w.exe.is_empty() && w.exe.eq_ignore_ascii_case(target_exe) {
        return Some(10);
    }
    matches_exe_name(source, w.exe).then_some(10)
}

/// Picks the best window (`windows` ordered front to back) for the active SMTC session.
/// For browsers and PWAs sharing an executable, prioritizes windows whose title matches the track or web player.
pub fn media_window(source: &str, title: &str, artist: &str, target_exe: &str, windows: &[MediaWin], active: isize) -> Option<isize> {
    const MUSIC_PLAYERS: &[&str] = &["youtube music", "spotify", "apple music", "soundcloud", "deezer", "tidal", "bandcamp", "qobuz", "pandora"];
    const MEDIA_SITES: &[&str] = &["youtube", "twitch", "netflix", "plex", "jellyfin"];

    let title_q = title.trim().to_lowercase();
    let artist_q = artist.trim().to_lowercase();
    let has_artist = artist_q.chars().count() >= 3;

    let scored: Vec<(isize, i32)> = windows
        .iter()
        .filter_map(|w| {
            let mut score = matches_media_source(source, target_exe, w)?;
            let wt = w.title.to_lowercase();
            if !title_q.is_empty() && wt.contains(&title_q) {
                score += 100;
            }
            if MUSIC_PLAYERS.iter().any(|p| wt.contains(p)) {
                score += 40;
            } else if MEDIA_SITES.iter().any(|p| wt.contains(p)) {
                score += 20;
            }
            if has_artist && wt.contains(&artist_q) {
                score += 30;
            }
            Some((w.hwnd, score))
        })
        .collect();

    let best = scored.iter().map(|s| s.1).max()?;
    let top: Vec<isize> = scored.into_iter().filter(|s| s.1 == best).map(|s| s.0).collect();
    to_show(&top, active)
}

/// Finds the installed app behind an SMTC source (`"Spotify.exe"`, Store AUMID, or full exe path)
/// so a tray-minimized or closed player can be restored cleanly via `shell:AppsFolder`.
pub fn media_app(source: &str, apps: &[MediaApp]) -> Option<usize> {
    if source.is_empty() {
        return None;
    }
    let src_file = file_name(source);
    let src_stem = strip_exe(src_file);

    apps.iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let score = if a.id.eq_ignore_ascii_case(source) {
                100
            } else if !a.target.is_empty() && a.target.eq_ignore_ascii_case(source) {
                90
            } else if same_aumid_family(a.id, source) {
                80
            } else if !a.target.is_empty() && file_name(a.target).eq_ignore_ascii_case(src_file) {
                70
            } else if !a.target.is_empty() && matches_exe_name(source, a.target) {
                60
            } else if !src_stem.is_empty() {
                let entry_matches = a.id.rsplit_once('!').is_some_and(|(_, entry)| entry.eq_ignore_ascii_case(src_stem));
                let name_matches = !a.name.is_empty() && a.name.eq_ignore_ascii_case(src_stem);
                match (entry_matches, name_matches) {
                    (true, true) => 50,
                    (true, false) | (false, true) => 40,
                    (false, false) => return None,
                }
            } else {
                return None;
            };
            Some((i, score))
        })
        .max_by_key(|&(_, score)| score)
        .map(|(i, _)| i)
}

/// Finds the running system-tray icon corresponding to an SMTC source when no visible window exists.
pub fn media_tray(source: &str, icons: &[MediaTray]) -> Option<usize> {
    if source.is_empty() {
        return None;
    }
    let src_stem = strip_exe(file_name(source)).to_lowercase();
    icons
        .iter()
        .enumerate()
        .filter_map(|(i, icon)| {
            let score = if !icon.exe.is_empty() && icon.exe.eq_ignore_ascii_case(source) {
                40
            } else if matches_exe_name(source, icon.exe) {
                30
            } else if src_stem.len() >= 3 && icon.tip.to_lowercase().contains(&src_stem) {
                10
            } else {
                return None;
            };
            Some((i, score))
        })
        .max_by_key(|&(_, score)| score)
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_window_matches_players_browsers_and_pwas() {
        let w = |hwnd, task, aumid, exe, title| MediaWin { hwnd, task, aumid, exe, title };
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        let spotify = r"C:\Users\Ada\AppData\Roaming\Spotify\Spotify.exe";

        let wins = [w(10, "Chrome", "Chrome", chrome, "Docs - Google Chrome"), w(20, spotify, "", spotify, "Spotify Free")];
        assert_eq!(media_window("Spotify.exe", "Northern Lights", "The Quiet Hours", "", &wins, 10), Some(20));

        let wins = [w(11, "Chrome", "Chrome", chrome, "Pull Requests - Google Chrome"), w(12, "Chrome", "Chrome", chrome, "Northern Lights - YouTube Music - Google Chrome")];
        assert_eq!(media_window("Chrome", "Northern Lights", "The Quiet Hours", chrome, &wins, 11), Some(12));

        let wins = [w(11, "Chrome", "Chrome", chrome, "Pull Requests - Google Chrome"), w(13, "ytm.lnk", "Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod", chrome, "YouTube Music")];
        assert_eq!(media_window("chrome.exe", "Unknown Track", "", chrome, &wins, 11), Some(13));

        let wins = [
            w(21, "Notes", "Notes", r"C:\Apps\Notes.exe", "Notes"),
            w(22, "MSEdge", "MSEdge", edge, "Rust Documentation - Microsoft Edge"),
            w(23, "MSEdge", "MSEdge", edge, "Calendar - Microsoft Edge"),
        ];
        assert_eq!(media_window("Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!App", "Lo-Fi Study", "", edge, &wins, 21), Some(22));
        assert_eq!(media_window("MSEdge", "Lo-Fi Study", "", edge, &wins, 23), Some(23));

        assert_eq!(media_window("", "Song", "Artist", "", &wins, 21), None);
        assert_eq!(media_window("AppleMusic.exe", "Song", "Artist", "", &wins, 21), None);
    }

    #[test]
    fn media_app_matches_tray_minimized_players_by_exe_name_aumid_or_store_name() {
        let apps = [
            MediaApp { id: "Chrome", name: "Google Chrome", target: r"C:\Program Files\Google\Chrome\Application\chrome.exe" },
            MediaApp { id: r"{7C5A40EF}\Spotify.lnk", name: "Spotify", target: r"C:\Users\Ada\AppData\Roaming\Spotify\Spotify.exe" },
            MediaApp { id: "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", name: "Apple Music", target: "" },
            MediaApp { id: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", name: "Spotify", target: "" },
        ];
        // Desktop Spotify publishes bare "Spotify.exe" via SMTC: matches desktop target first.
        assert_eq!(media_app("Spotify.exe", &apps), Some(1));
        // Store Spotify publishes full AUMID: exact id match wins.
        assert_eq!(media_app("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", &apps), Some(3));
        // Store-only Spotify when SMTC reports "Spotify.exe" (no target path on Store app).
        let store_only = [apps[0], apps[2], apps[3]];
        assert_eq!(media_app("Spotify.exe", &store_only), Some(2));
        // Store family match.
        assert_eq!(media_app("AppleInc.AppleMusicWin_nzyj5cx40ttqa!Music", &apps), Some(2));
        assert_eq!(media_app("", &apps), None);
        assert_eq!(media_app("UnknownPlayer.exe", &apps), None);
    }

    #[test]
    fn media_tray_matches_running_tray_icons() {
        let icons = [MediaTray { exe: r"C:\Program Files\Discord\Discord.exe", tip: "Discord" }, MediaTray { exe: r"C:\Portable\MusicBee\MusicBee.exe", tip: "MusicBee - Playing" }];
        assert_eq!(media_tray("MusicBee.exe", &icons), Some(1));
        assert_eq!(media_tray("Discord", &icons), Some(0));
        assert_eq!(media_tray("VLC.exe", &icons), None);
    }
}

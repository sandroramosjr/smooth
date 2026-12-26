//! Fork-specific matching from active media sessions (SMTC) to the best open window.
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

fn matches_media_source(source: &str, target_exe: &str, w: &MediaWin) -> Option<i32> {
    if source.is_empty() {
        return None;
    }
    if w.aumid.eq_ignore_ascii_case(source) || w.task.eq_ignore_ascii_case(source) {
        return Some(20);
    }
    let sub_aumid = w.aumid.len() > source.len() && w.aumid.get(..source.len()).is_some_and(|p| p.eq_ignore_ascii_case(source)) && matches!(w.aumid.as_bytes()[source.len()], b'.' | b'_');
    let same_family = source.split_once('!').is_some_and(|(fam, _)| w.aumid.split_once('!').is_some_and(|(wf, _)| wf.eq_ignore_ascii_case(fam)));
    if sub_aumid || same_family {
        return Some(10);
    }
    if !target_exe.is_empty() && !w.exe.is_empty() && w.exe.eq_ignore_ascii_case(target_exe) {
        return Some(10);
    }
    if w.exe.is_empty() {
        return None;
    }
    if w.exe.eq_ignore_ascii_case(source) {
        return Some(10);
    }
    fn strip_exe(s: &str) -> &str {
        match s.rsplit_once('.') {
            Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
            _ => s,
        }
    }
    let exe_file = w.exe.rsplit(['\\', '/']).next().unwrap_or(w.exe);
    let exe_stem = strip_exe(exe_file);
    let src_file = source.rsplit(['\\', '/']).next().unwrap_or(source);
    let src_stem = strip_exe(src_file);
    let edge = exe_stem.eq_ignore_ascii_case("msedge") && source.to_ascii_lowercase().starts_with("microsoft.microsoftedge");
    (exe_file.eq_ignore_ascii_case(source) || (!src_stem.is_empty() && exe_stem.eq_ignore_ascii_case(src_stem)) || edge).then_some(10)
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
}

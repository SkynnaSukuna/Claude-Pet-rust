//! Tells music apart from films and videos.
//!
//! Only clear signs of music count. A browser calls everything it plays music,
//! so for browsers and unknown apps the page has to show it: a music site's
//! name next to the track in the tab title, or an album, which music sites
//! fill in and video sites don't. Anything unclear is treated as not music.

const MUSIC_APPS: &[&str] = &[
    "spotify",
    "itunes",
    "applemusic",
    "apple music",
    "aimp",
    "foobar",
    "winamp",
    "musicbee",
    "deezer",
    "tidal",
    "amazonmusic",
    "amazon music",
    "zunemusic",
    "vkmusic",
    "vk music",
    "soundcloud",
    "youtube music",
    "ytmusic",
    "cider",
    "qobuz",
    "mediamonkey",
    "clementine",
    "strawberry",
    "audacious",
];
const VIDEO_APPS: &[&str] = &[
    "vlc",
    "mpc-hc",
    "mpc-be",
    "mpv",
    "potplayer",
    "zunevideo",
    "netflix",
    "kinopoisk",
    "kmplayer",
    "plex",
    "kodi",
    "primevideo",
    "disney",
    "twitch",
    "youtube",
];
/// Names that music sites put in the title of their tab, and their addresses.
const MUSIC_SITES: &[&str] = &[
    "youtube music",
    "music.youtube",
    "spotify",
    "яндекс музыка",
    "яндекс.музыка",
    "yandex music",
    "music.yandex",
    "soundcloud",
    "deezer",
    "apple music",
    "music.apple",
    "bandcamp",
    "tidal",
    "vk музыка",
    "vk music",
    "music.vk",
    "last.fm",
    "zvuk.com",
];
const VIDEO_SITES: &[&str] = &[
    "youtube",
    "ok.ru",
    "одноклассники",
    "vk видео",
    "vk video",
    "vkvideo",
    "rutube",
    "twitch",
    "netflix",
    "кинопоиск",
    "kinopoisk",
    "ivi.ru",
    "okko",
    "vimeo",
    "dailymotion",
    "tiktok",
    "дзен",
    "dzen.ru",
    "bilibili",
    "prime video",
    "disney+",
    "crunchyroll",
    "rezka",
    "lordfilm",
];

/// One thing the system says is playing. `kind` is "music", "video" or "".
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MediaSession {
    pub app: String,
    pub playing: bool,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub album: String,
}

/// What was decided about the tracks seen lately, by app and title, so that a
/// track stays music after its tab goes out of sight.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    tracks: Vec<(String, String, bool)>,
}

impl Memory {
    pub fn new() -> Memory {
        Memory::default()
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    fn was_music(&self, app: &str, title: &str) -> bool {
        self.tracks
            .iter()
            .any(|(a, t, music)| *music && a == app && t == title)
    }

    fn remember(&mut self, app: &str, title: &str, music: bool) {
        if self.tracks.len() > 50 {
            self.tracks.clear();
        }
        match self
            .tracks
            .iter_mut()
            .find(|(a, t, _)| a == app && t == title)
        {
            Some(track) => track.2 = music,
            None => self
                .tracks
                .push((app.to_string(), title.to_string(), music)),
        }
    }
}

fn names_any(text: &str, names: &[&str]) -> bool {
    names.iter().any(|name| text.contains(name))
}

/// Decide if one playing thing is music. Returns the answer and the reason.
///
/// `always` holds the lower-case names of the apps the user chose to always
/// dance to.
pub fn judge(
    session: &MediaSession,
    window_titles: &[String],
    always: &[String],
    memory: Option<&mut Memory>,
) -> (bool, &'static str) {
    let app = session.app.to_lowercase();
    if always.contains(&app) {
        return (true, "you chose to always dance to this app");
    }
    if session.kind == "video" {
        return (false, "the app says it is a video");
    }
    if names_any(&app, MUSIC_APPS) || (app.contains("yandex") && app.contains("music")) {
        return (true, "a music app");
    }
    if names_any(&app, VIDEO_APPS) {
        return (false, "a video player");
    }

    let title = session.title.trim().to_lowercase();
    // The window showing this very track or video; what is left of its title
    // after the track's own name is the site and the browser.
    let mut around = String::new();
    let mut has_tab = false;
    if title.chars().count() >= 3 {
        for tab in window_titles {
            let tab = tab.to_lowercase();
            if tab.contains(&title) {
                has_tab = true;
                around.push_str(&tab.replace(&title, " "));
                around.push(' ');
            }
        }
    }
    let artist = session.artist.trim().to_lowercase();
    if artist.contains('.') && !artist.contains(' ') {
        // A bare address, which browsers show when the page names no artist.
        around.push_str(&artist);
    }

    let verdict = if names_any(&around, MUSIC_SITES) {
        (true, "a music site")
    } else if names_any(&around, VIDEO_SITES) {
        (false, "a video site")
    } else if !session.album.trim().is_empty() {
        (true, "it has an album, as music does")
    } else if has_tab {
        (false, "its page is not a music site")
    } else if memory
        .as_ref()
        .is_some_and(|memory| memory.was_music(&app, &title))
    {
        return (true, "the same track as before");
    } else {
        (false, "no sign that it is music")
    };
    if let Some(memory) = memory {
        memory.remember(&app, &title, verdict.0);
    }
    verdict
}

/// Return whether music is playing and a short text saying what is playing.
pub fn classify(
    sessions: &[MediaSession],
    window_titles: &[String],
    always: &[String],
    memory: Option<&mut Memory>,
) -> (bool, String) {
    let (playing, name, _) = classify_with_app(sessions, window_titles, always, memory);
    (playing, name)
}

/// The classification and the app of the session that decided it.
pub(crate) fn classify_with_app(
    sessions: &[MediaSession],
    window_titles: &[String],
    always: &[String],
    mut memory: Option<&mut Memory>,
) -> (bool, String, String) {
    let mut first: Option<(&MediaSession, &'static str)> = None;
    for session in sessions.iter().filter(|session| session.playing) {
        let (is_music, reason) = judge(session, window_titles, always, memory.as_deref_mut());
        if is_music {
            let name = match (session.artist.is_empty(), session.title.is_empty()) {
                (false, false) => format!("{} - {}", session.artist, session.title),
                (false, true) => session.artist.clone(),
                (true, false) => session.title.clone(),
                (true, true) => session.app.clone(),
            };
            return (true, name, session.app.clone());
        }
        first.get_or_insert((session, reason));
    }
    match first {
        Some((session, reason)) => {
            let name = if session.title.is_empty() {
                &session.app
            } else {
                &session.title
            };
            (
                false,
                format!("not music ({reason}): {name}"),
                session.app.clone(),
            )
        }
        None => (false, String::from("nothing is playing"), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A playing session; `fields` are "kind=", "title=", "artist=", "album=" or "paused".
    fn session(app: &str, fields: &[&str]) -> MediaSession {
        let mut session = MediaSession {
            app: app.to_string(),
            playing: true,
            ..MediaSession::default()
        };
        for field in fields {
            match field.split_once('=') {
                Some(("kind", value)) => session.kind = value.to_string(),
                Some(("title", value)) => session.title = value.to_string(),
                Some(("artist", value)) => session.artist = value.to_string(),
                Some(("album", value)) => session.album = value.to_string(),
                None if *field == "paused" => session.playing = false,
                _ => panic!("unknown field {field}"),
            }
        }
        session
    }

    fn titles(list: &[&str]) -> Vec<String> {
        list.iter().map(|title| title.to_string()).collect()
    }

    #[test]
    fn music_is_told_apart_from_films_and_youtube() {
        #[rustfmt::skip]
        let cases: &[(MediaSession, &[&str], bool)] = &[
            (session("Spotify.exe", &["title=Song", "artist=Band"]), &[], true),
            (session("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", &[]), &[], true),
            (session("ru.yandex.desktop.music", &[]), &[], true),
            (session("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", &["kind=music"]), &[], true),
            (session("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", &["kind=video"]), &[], false),
            (session("vlc.exe", &["kind=music"]), &[], false),
            (session("Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo", &[]), &[], false),
            // A YouTube video: the browser calls it music, but there is no album.
            (session("chrome.exe", &["kind=music", "title=Funny cats", "artist=Some Channel"]), &["Funny cats - YouTube - Google Chrome"], false),
            (session("MSEdge", &["kind=music", "title=Film"]), &["Кинопоиск - Microsoft Edge"], false),
            (session("chrome.exe", &["kind=music", "title=Song", "artist=Band", "album=LP"]), &["New tab - Google Chrome"], true),
            (session("chrome.exe", &["kind=music", "title=Song"]), &["Song - YouTube Music - Google Chrome"], true),
            (session("firefox.exe", &["title=Трек"]), &["Трек — Яндекс Музыка — Mozilla Firefox"], true),
            (session("chrome.exe", &["kind=music", "title=Song", "artist=Band", "album=LP"]), &["Song • Band - Google Chrome"], true),
            (session("chrome.exe", &["kind=music", "title=Song", "artist=music.yandex.ru"]), &[], true),
            // A film on ok.ru: the tab title is only the film's name, even with a music tab open elsewhere.
            (session("chrome.exe", &["kind=music", "title=Дивергент", "artist=Uploader"]), &["Дивергент - Google Chrome", "Яндекс Музыка - Google Chrome"], false),
            (session("chrome.exe", &["kind=music", "title=Дивергент", "artist=ok.ru", "album=OK"]), &[], false),
            // The same film in a browser this program has never heard of.
            (session("SomeNewBrowser", &["kind=music", "title=Дивергент"]), &["Дивергент - Some New Browser"], false),
            (session("chrome.exe", &["kind=music", "title=Top Spotify hits"]), &["Top Spotify hits - YouTube - Google Chrome"], false),
            (session("chrome.exe", &["kind=music", "title=Clip", "album=LP"]), &["Clip - YouTube - Google Chrome"], false),
            (session("Spotify.exe", &["paused"]), &[], false),
            (session("SomePlayer.exe", &["kind=music", "title=Song", "album=LP"]), &[], true),
            (session("SomePlayer.exe", &["kind=music", "title=Song"]), &[], false),
            (session("SomePlayer.exe", &[]), &[], false),
        ];
        for (number, (session, windows, expected)) in cases.iter().enumerate() {
            let (is_music, what) =
                classify(std::slice::from_ref(session), &titles(windows), &[], None);
            assert_eq!(
                is_music, *expected,
                "case {number}: {session:?} with {windows:?} gave {what:?}"
            );
        }
    }

    #[test]
    fn each_verdict_comes_with_its_reason() {
        let reason =
            |session: &MediaSession, windows: &[&str]| judge(session, &titles(windows), &[], None);
        assert_eq!(
            reason(&session("Spotify.exe", &[]), &[]),
            (true, "a music app")
        );
        assert_eq!(
            reason(&session("Spotify.exe", &["kind=video"]), &[]),
            (false, "the app says it is a video")
        );
        assert_eq!(
            reason(&session("vlc.exe", &[]), &[]),
            (false, "a video player")
        );
        let film = session(
            "chrome.exe",
            &["kind=music", "title=Дивергент", "artist=Uploader"],
        );
        assert_eq!(
            reason(&film, &["Дивергент - Google Chrome"]),
            (false, "its page is not a music site")
        );
        assert_eq!(
            reason(&film, &["Дивергент — смотреть на OK.RU - Google Chrome"]),
            (false, "a video site")
        );
        assert_eq!(
            reason(&film, &["ДИВЕРГЕНТ | Одноклассники - Google Chrome"]),
            (false, "a video site")
        );
        assert_eq!(
            reason(&film, &["Inbox - Google Chrome"]),
            (false, "no sign that it is music")
        );
        let song = session("chrome.exe", &["kind=music", "title=Song", "album=LP"]);
        assert_eq!(reason(&song, &[]), (true, "it has an album, as music does"));
        assert_eq!(
            reason(&song, &["Song - SoundCloud - Google Chrome"]),
            (true, "a music site")
        );
        // A title too short to look for in the window titles finds no tab.
        let short = session("chrome.exe", &["title=Go"]);
        assert_eq!(
            reason(&short, &["Go - Spotify - Google Chrome"]),
            (false, "no sign that it is music")
        );
        // An artist with a space is a name, not an address.
        let named = session("chrome.exe", &["title=Song", "artist=music.yandex.ru fans"]);
        assert_eq!(reason(&named, &[]), (false, "no sign that it is music"));
    }

    #[test]
    fn a_paused_video_does_not_hide_playing_music() {
        let sessions = [
            session("chrome.exe", &["kind=music", "title=Funny cats"]),
            session("Spotify.exe", &["title=Song", "artist=Band"]),
        ];
        assert_eq!(
            classify(&sessions, &[], &[], None),
            (true, String::from("Band - Song"))
        );
        assert_eq!(
            classify(&sessions[..1], &[], &[], None),
            (
                false,
                String::from("not music (no sign that it is music): Funny cats")
            )
        );
        assert_eq!(
            classify(&[], &[], &[], None),
            (false, String::from("nothing is playing"))
        );
        assert_eq!(
            classify(&[session("Spotify.exe", &[])], &[], &[], None).1,
            "Spotify.exe"
        );
        assert_eq!(
            classify(&[session("Spotify.exe", &["title=Song"])], &[], &[], None).1,
            "Song"
        );
        assert_eq!(
            classify(&[session("vlc.exe", &[])], &[], &[], None).1,
            "not music (a video player): vlc.exe"
        );
    }

    #[test]
    fn a_track_stays_music_when_its_tab_goes_out_of_sight_but_the_next_one_must_show_it_again() {
        let mut memory = Memory::new();
        let mut check = |session: &MediaSession, windows: &[&str]| {
            classify(
                std::slice::from_ref(session),
                &titles(windows),
                &[],
                Some(&mut memory),
            )
            .0
        };
        let track = session("chrome.exe", &["kind=music", "title=Song"]);
        assert!(check(&track, &["Song | SoundCloud - Google Chrome"]));
        assert!(check(&track, &["Inbox - Google Chrome"]));
        let film = session("chrome.exe", &["kind=music", "title=Дивергент"]);
        assert!(!check(&film, &["Inbox - Google Chrome"]));
        assert!(!check(&track, &["Song - Some Video Site - Google Chrome"]));
        assert!(!check(&track, &["Inbox - Google Chrome"]));
    }

    #[test]
    fn the_memory_stays_small() {
        let mut memory = Memory::new();
        for number in 0..200 {
            let track = session(
                "chrome.exe",
                &["kind=music", &format!("title=Song number {number}")],
            );
            judge(&track, &[], &[], Some(&mut memory));
            assert!(memory.len() <= 51);
        }
        assert!(!memory.is_empty());
    }

    #[test]
    fn the_user_can_choose_to_always_dance_to_an_app() {
        let sessions = [session("SomePlayer.exe", &["title=Song"])];
        assert!(!classify(&sessions, &[], &[], None).0);
        assert!(classify(&sessions, &[], &[String::from("someplayer.exe")], None).0);
        // Even when the app itself says it shows a video.
        let video = [session("SomePlayer.exe", &["kind=video"])];
        assert!(classify(&video, &[], &[String::from("someplayer.exe")], None).0);
    }
}

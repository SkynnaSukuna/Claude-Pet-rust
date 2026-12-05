//! Answers two questions for the pet: is music playing, and did a beat just
//! land.
//!
//! Two background sources feed one `MusicWatcher`:
//! - the system's list of playing media says which app is playing what, which
//!   is how music is told apart from films and videos;
//! - the sound card's own output gives the beats.

use std::fmt::Write;

use crate::judge::{classify_with_app, judge, MediaSession, Memory};

/// Sound counts as still playing for this long after the last loud moment.
const QUIET_AFTER: f64 = 1.5;
/// Music is on but nothing was heard for this long: the speakers were
/// probably switched, so the sound output is opened again.
const REOPEN_AFTER: f64 = 6.0;
/// Listening goes on this long after it stops being needed, so that the gap
/// between two tracks doesn't close and open the sound output.
const LINGER: f64 = 5.0;
/// How steady the beat has to be to count as steady, and to stay so.
const STEADY_FROM: f32 = 0.3;
const STEADY_DOWN_TO: f32 = 0.22;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Music apps and music sites only.
    Music,
    /// Any sound with a steady beat, whatever plays it.
    Any,
    Off,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Music => "music",
            Mode::Any => "any",
            Mode::Off => "off",
        }
    }

    pub fn parse(text: &str) -> Mode {
        match text {
            "any" => Mode::Any,
            "off" => Mode::Off,
            _ => Mode::Music,
        }
    }
}

/// The answer of one `poll`.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Heard {
    pub playing: bool,
    /// Loudness next to the usual loudness of this music: 0 quiet, 0.5 usual, 1 loud.
    pub energy: f32,
    /// The track changed since the last poll.
    pub new_song: bool,
}

/// The system's list of playing media and the titles of the open windows.
pub trait MediaSource {
    fn start(&mut self) {}
    fn stop(&mut self) {}
    /// Switch the reading on or off. It is on at first.
    fn watch(&mut self, _on: bool) {}
    /// False when the list can't be read at all.
    fn available(&self) -> bool;
    /// Why the list can't be read, or "" when it can.
    fn error(&self) -> String;
    /// Copy the latest list and window titles over the given ones if they
    /// changed since the last call, and say whether they did. Must not block.
    fn read(&mut self, sessions: &mut Vec<MediaSession>, titles: &mut Vec<String>) -> bool;
}

/// What the sound output is doing right now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sound {
    /// False when the sound output can't be listened to.
    pub available: bool,
    /// Seconds since the last audible sound; very large if there was none.
    pub quiet_for: f64,
    /// Smoothed loudness, 0..1.
    pub level: f32,
    /// How steady the beat is, see `BeatTracker::rhythm`.
    pub rhythm: f32,
}

/// Listens to what the computer itself is playing and finds the beats.
pub trait SoundSource {
    fn start(&mut self) {}
    fn stop(&mut self) {}
    /// Open the sound output again, for when the speakers were switched.
    fn restart(&mut self) {}
    /// Switch the listening on or off. It is off at first.
    fn listen(&mut self, _on: bool) {}
    /// `now` is the same clock as in `MusicWatcher::poll`. Must not block.
    fn sound(&mut self, now: f64) -> Sound;
    /// Move the strengths of the beats found since the last call to `beats`.
    fn take_beats(&mut self, beats: &mut Vec<f32>);
    /// One line for the report: whether it works, and the error if not.
    fn describe(&self) -> String;
}

#[cfg(not(windows))]
mod silent {
    use super::{MediaSession, MediaSource, Sound, SoundSource};

    /// Stands in for both sources where there is nothing to ask.
    pub struct Nothing;

    const WINDOWS_ONLY: &str = "works on Windows only";

    impl MediaSource for Nothing {
        fn available(&self) -> bool {
            false
        }
        fn error(&self) -> String {
            String::from(WINDOWS_ONLY)
        }
        fn read(&mut self, _sessions: &mut Vec<MediaSession>, _titles: &mut Vec<String>) -> bool {
            false
        }
    }

    impl SoundSource for Nothing {
        fn sound(&mut self, _now: f64) -> Sound {
            Sound {
                available: false,
                quiet_for: f64::INFINITY,
                level: 0.0,
                rhythm: 0.0,
            }
        }
        fn take_beats(&mut self, _beats: &mut Vec<f32>) {}
        fn describe(&self) -> String {
            format!("does not work: {WINDOWS_ONLY}")
        }
    }
}

pub struct MusicWatcher {
    media: Box<dyn MediaSource + Send>,
    sound: Box<dyn SoundSource + Send>,
    mode: Mode,
    always: Vec<String>,
    sessions: Vec<MediaSession>,
    titles: Vec<String>,
    memory: Memory,
    /// The sessions have to be judged again although they did not change.
    rejudge: bool,
    is_music: bool,
    what: String,
    app: String,
    playing: bool,
    steady: bool,
    energy: f32,
    usual_level: f32,
    /// The text of what played when the pet last danced, to notice a new song.
    song: Option<String>,
    watching: bool,
    listening: bool,
    needed_at: f64,
    reopened: f64,
    polled: Option<f64>,
    heard: Sound,
}

impl MusicWatcher {
    /// A watcher on the real system: Windows' list of playing media and the
    /// sound output. On other systems it hears nothing.
    pub fn system() -> MusicWatcher {
        #[cfg(windows)]
        let watcher = MusicWatcher::new(
            Box::new(crate::win::media::MediaList::new()),
            Box::new(crate::win::audio::Loopback::new()),
        );
        #[cfg(not(windows))]
        let watcher = MusicWatcher::new(Box::new(silent::Nothing), Box::new(silent::Nothing));
        watcher
    }

    /// A watcher on the given sources.
    pub fn new(
        media: Box<dyn MediaSource + Send>,
        sound: Box<dyn SoundSource + Send>,
    ) -> MusicWatcher {
        MusicWatcher {
            media,
            sound,
            mode: Mode::Music,
            always: Vec::new(),
            sessions: Vec::new(),
            titles: Vec::new(),
            memory: Memory::new(),
            rejudge: false,
            is_music: false,
            what: String::from("nothing is playing"),
            app: String::new(),
            playing: false,
            steady: false,
            energy: 0.5,
            usual_level: 0.0,
            song: None,
            watching: true,
            listening: false,
            needed_at: f64::NEG_INFINITY,
            reopened: f64::NEG_INFINITY,
            polled: None,
            heard: Sound {
                available: true,
                quiet_for: f64::INFINITY,
                level: 0.0,
                rhythm: 0.0,
            },
        }
    }

    /// Start and stop the background listening.
    pub fn start(&mut self) {
        self.media.start();
        self.sound.start();
        self.watching = true;
        self.listening = false;
    }

    pub fn stop(&mut self) {
        self.media.stop();
        self.sound.stop();
    }

    /// `now` is seconds on any steady clock. `beats` is emptied and then gets
    /// the strengths of the beats since the last call (only while playing).
    pub fn poll(&mut self, now: f64, beats: &mut Vec<f32>) -> Heard {
        beats.clear();
        let watch = self.mode != Mode::Off;
        if watch != self.watching {
            self.watching = watch;
            self.media.watch(watch);
        }
        if self.media.read(&mut self.sessions, &mut self.titles) || self.rejudge {
            self.rejudge = false;
            (self.is_music, self.what, self.app) = classify_with_app(
                &self.sessions,
                &self.titles,
                &self.always,
                Some(&mut self.memory),
            );
        }

        // The sound is only listened to while it can change the answer.
        let needed = match self.mode {
            Mode::Music => self.is_music,
            Mode::Any => true,
            Mode::Off => false,
        };
        if needed {
            self.needed_at = now;
        }
        let listen = needed || (self.mode != Mode::Off && now - self.needed_at < LINGER);
        if listen != self.listening {
            self.listening = listen;
            self.sound.listen(listen);
            if listen {
                self.reopened = now;
            }
        }

        let sound = self.sound.sound(now);
        self.heard = sound;
        let heard = sound.available && sound.quiet_for < QUIET_AFTER;
        self.steady = heard
            && sound.rhythm
                >= if self.steady {
                    STEADY_DOWN_TO
                } else {
                    STEADY_FROM
                };
        self.playing = match self.mode {
            Mode::Off => false,
            Mode::Any if sound.available => self.steady,
            _ => self.is_music && (heard || !sound.available),
        };

        let silent_for = sound.quiet_for.min(now - self.reopened);
        if self.is_music && self.listening && sound.available && silent_for > REOPEN_AFTER {
            self.reopened = now;
            self.sound.restart();
        }

        if self.playing && sound.level > 0.0 {
            // The usual level follows the music slowly, over about ten seconds.
            let step = self
                .polled
                .map_or(1.0, |polled| ((now - polled) / 10.0).clamp(0.0, 1.0))
                as f32;
            let step = if self.usual_level > 0.0 { step } else { 1.0 };
            self.usual_level += (sound.level - self.usual_level) * step;
            self.energy = (sound.level / self.usual_level - 0.5).clamp(0.0, 1.0);
            if !self.steady {
                self.energy = self.energy.min(0.2); // no clear beat: dance gently
            }
        } else {
            self.energy = 0.5;
        }
        self.polled = Some(now);

        self.sound.take_beats(beats);
        let mut new_song = false;
        if self.playing {
            match &mut self.song {
                Some(song) if *song == self.what => {}
                Some(song) => {
                    new_song = true;
                    song.clone_from(&self.what);
                }
                None => self.song = Some(self.what.clone()),
            }
        } else {
            beats.clear();
        }
        Heard {
            playing: self.playing,
            energy: self.energy,
            new_song,
        }
    }

    /// One line for the menu saying what is playing and why it does or doesn't count.
    pub fn status(&self) -> String {
        if self.mode == Mode::Off {
            return String::from("Music: off");
        }
        if self.mode == Mode::Music && !self.media.available() {
            return format!("Music: can't tell what is playing ({})", self.media.error());
        }
        if self.mode == Mode::Any && self.heard.available {
            let line = if self.playing {
                "Sound: has a beat"
            } else {
                "Sound: no steady beat"
            };
            return String::from(line);
        }
        let beat = match (self.playing, self.heard.available) {
            (false, _) => "",
            (true, true) => " (following the beat)",
            (true, false) => " (own tempo)",
        };
        format!("Music: {}{beat}", self.what)
    }

    /// The app whose sound decided the last answer ("" if nothing plays).
    pub fn app(&self) -> &str {
        &self.app
    }

    /// True while the sound has a steady beat, as music does and speech doesn't.
    pub fn steady(&self) -> bool {
        self.steady
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    /// Apps the user chose to always dance to (lower-case names).
    pub fn always(&self) -> &[String] {
        &self.always
    }
    pub fn set_always(&mut self, app: &str, on: bool) {
        let app = app.to_lowercase();
        self.always.retain(|a| *a != app);
        if on && !app.is_empty() {
            self.always.push(app);
        }
        self.rejudge = true;
    }

    /// A few lines saying everything the watcher sees right now, for the
    /// "Save music report" menu item.
    pub fn report(&self) -> String {
        let yes = |on: bool| if on { "yes" } else { "no" };
        let mut text = String::new();
        // Writing to a String can't fail.
        let _ = self.write_report(&mut text, yes);
        text
    }

    fn write_report(&self, text: &mut String, yes: fn(bool) -> &'static str) -> std::fmt::Result {
        writeln!(text, "clawdpet {} music report", env!("CARGO_PKG_VERSION"))?;
        let meaning = match self.mode {
            Mode::Music => "music apps and music sites only",
            Mode::Any => "any sound with a steady beat",
            Mode::Off => "never dance",
        };
        writeln!(text, "dance to: {} ({meaning})", self.mode.as_str())?;
        let always = if self.always.is_empty() {
            String::from("no app")
        } else {
            self.always.join(", ")
        };
        writeln!(text, "always dance to: {always}")?;
        writeln!(text, "menu line: {}", self.status())?;
        writeln!(
            text,
            "answer: dancing {}, music by the list of playing media {}, steady beat {}, energy {:.2}",
            yes(self.playing),
            yes(self.is_music),
            yes(self.steady),
            self.energy,
        )?;

        let media = match (self.media.available(), self.watching) {
            (false, _) => format!("does not work: {}", self.media.error()),
            (true, false) => String::from("switched off (dance to: off)"),
            (true, true) => String::from("works"),
        };
        writeln!(text, "list of playing media: {media}")?;
        writeln!(text, "playing media ({}):", self.sessions.len())?;
        let mut memory = self.memory.clone();
        for (number, session) in self.sessions.iter().enumerate() {
            writeln!(
                text,
                "  {}. app {:?}, {}, kind {:?}, title {:?}, artist {:?}, album {:?}",
                number + 1,
                session.app,
                if session.playing {
                    "playing"
                } else {
                    "not playing"
                },
                session.kind,
                session.title,
                session.artist,
                session.album,
            )?;
            let (is_music, reason) = judge(session, &self.titles, &self.always, Some(&mut memory));
            writeln!(
                text,
                "     -> {}: {reason}",
                if is_music { "music" } else { "not music" }
            )?;
        }
        writeln!(text, "tracks remembered as judged: {}", self.memory.len())?;
        writeln!(text, "windows ({}):", self.titles.len())?;
        for title in &self.titles {
            writeln!(text, "  {title:?}")?;
        }

        writeln!(text, "sound output: {}", self.sound.describe())?;
        writeln!(text, "  wanted now: {}", yes(self.listening))?;
        let last_sound = if self.heard.quiet_for < 1e6 {
            format!("{:.1} s ago", self.heard.quiet_for.max(0.0))
        } else {
            String::from("never")
        };
        writeln!(
            text,
            "  level {:.4} (audible above 0.004), last audible sound {last_sound} (counts for {QUIET_AFTER} s)",
            self.heard.level,
        )?;
        writeln!(
            text,
            "  steady beat {:.2} (starts at {STEADY_FROM}, stays down to {STEADY_DOWN_TO})",
            self.heard.rhythm,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Default)]
    struct FakeMedia {
        broken: bool,
        watching: Option<bool>,
        reads: usize,
        sessions: Vec<MediaSession>,
        titles: Vec<String>,
    }

    struct FakeAudio {
        available: bool,
        last_sound: f64,
        rhythm: f32,
        level: f32,
        beats: Vec<f32>,
        restarts: usize,
        listening: bool,
        switches: usize,
    }

    struct Shared<T>(Arc<Mutex<T>>);

    impl MediaSource for Shared<FakeMedia> {
        fn watch(&mut self, on: bool) {
            self.0.lock().unwrap().watching = Some(on);
        }
        fn available(&self) -> bool {
            !self.0.lock().unwrap().broken
        }
        fn error(&self) -> String {
            String::from(if self.available() { "" } else { "no access" })
        }
        fn read(&mut self, sessions: &mut Vec<MediaSession>, titles: &mut Vec<String>) -> bool {
            let mut media = self.0.lock().unwrap();
            if *sessions == media.sessions && *titles == media.titles {
                return false;
            }
            media.reads += 1;
            sessions.clone_from(&media.sessions);
            titles.clone_from(&media.titles);
            true
        }
    }

    impl SoundSource for Shared<FakeAudio> {
        fn restart(&mut self) {
            self.0.lock().unwrap().restarts += 1;
        }
        fn listen(&mut self, on: bool) {
            let mut audio = self.0.lock().unwrap();
            audio.listening = on;
            audio.switches += 1;
        }
        fn sound(&mut self, now: f64) -> Sound {
            let audio = self.0.lock().unwrap();
            Sound {
                available: audio.available,
                quiet_for: now - audio.last_sound,
                level: audio.level,
                rhythm: audio.rhythm,
            }
        }
        fn take_beats(&mut self, beats: &mut Vec<f32>) {
            beats.append(&mut self.0.lock().unwrap().beats);
        }
        fn describe(&self) -> String {
            String::from(if self.0.lock().unwrap().available {
                "listening (fake)"
            } else {
                "does not work: fake"
            })
        }
    }

    /// A watcher on fake sources, with a clock that starts at 100 s.
    struct Setup {
        watcher: MusicWatcher,
        media: Arc<Mutex<FakeMedia>>,
        audio: Arc<Mutex<FakeAudio>>,
        now: f64,
    }

    impl Setup {
        fn new(mode: Mode, audio_works: bool) -> Setup {
            let media = Arc::new(Mutex::new(FakeMedia::default()));
            let audio = Arc::new(Mutex::new(FakeAudio {
                available: audio_works,
                last_sound: -1e9,
                rhythm: 0.5,
                level: 0.0,
                beats: Vec::new(),
                restarts: 0,
                listening: false,
                switches: 0,
            }));
            let mut watcher = MusicWatcher::new(
                Box::new(Shared(media.clone())),
                Box::new(Shared(audio.clone())),
            );
            watcher.set_mode(mode);
            Setup {
                watcher,
                media,
                audio,
                now: 100.0,
            }
        }

        fn audio(&self) -> MutexGuard<'_, FakeAudio> {
            self.audio.lock().unwrap()
        }

        fn play(&self, sessions: &[MediaSession]) {
            self.media.lock().unwrap().sessions = sessions.to_vec();
        }

        /// Something audible is coming out of the speakers right now.
        fn sound_now(&self) {
            self.audio().last_sound = self.now;
        }

        fn poll(&mut self) -> (bool, Vec<f32>) {
            let mut beats = vec![9.0];
            let heard = self.watcher.poll(self.now, &mut beats);
            (heard.playing, beats)
        }

        fn heard(&mut self) -> Heard {
            self.watcher.poll(self.now, &mut Vec::new())
        }
    }

    fn session(app: &str, kind: &str, title: &str, artist: &str) -> MediaSession {
        MediaSession {
            app: app.to_string(),
            playing: true,
            kind: kind.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: String::new(),
        }
    }

    #[test]
    fn watcher_dances_to_music_but_not_to_a_film() {
        let mut t = Setup::new(Mode::Music, true);
        t.sound_now();
        t.audio().beats = vec![1.0, 2.0];
        t.play(&[session("chrome.exe", "music", "Film", "")]);
        assert_eq!(t.poll(), (false, vec![]));
        assert_eq!(
            t.watcher.status(),
            "Music: not music (no sign that it is music): Film"
        );
        assert_eq!(t.watcher.app(), "chrome.exe");

        t.audio().beats = vec![1.0, 2.0];
        t.play(&[session("Spotify.exe", "", "Song", "Band")]);
        assert_eq!(t.poll(), (true, vec![1.0, 2.0]));
        assert_eq!(
            t.watcher.status(),
            "Music: Band - Song (following the beat)"
        );
        assert_eq!(t.watcher.app(), "Spotify.exe");

        t.now += 3.0; // the song went quiet
        assert_eq!(t.poll(), (false, vec![]));

        t.play(&[]);
        t.poll();
        assert_eq!(t.watcher.status(), "Music: nothing is playing");
        assert_eq!(t.watcher.app(), "");
    }

    #[test]
    fn the_menu_app_is_the_music_session_even_when_a_video_comes_first() {
        let mut t = Setup::new(Mode::Music, true);
        t.sound_now();
        t.play(&[
            session("chrome.exe", "video", "Film", ""),
            session("Spotify.exe", "", "Song", "Band"),
        ]);
        assert!(t.poll().0);
        assert_eq!(t.watcher.app(), "Spotify.exe");
        assert_eq!(
            t.watcher.status(),
            "Music: Band - Song (following the beat)"
        );

        t.play(&[session("chrome.exe", "video", "Film", "")]);
        assert!(!t.poll().0);
        assert_eq!(t.watcher.app(), "chrome.exe");
    }

    #[test]
    fn a_film_in_a_browser_never_starts_the_dance_however_steady_its_sound() {
        let mut t = Setup::new(Mode::Music, true);
        t.media.lock().unwrap().titles = vec![String::from("Дивергент - Google Chrome")];
        t.play(&[session("chrome.exe", "music", "Дивергент", "Uploader")]);
        t.audio().rhythm = 0.9;
        t.audio().level = 0.3;
        for _ in 0..200 {
            t.now += 0.05;
            t.sound_now();
            t.audio().beats = vec![1.0];
            assert_eq!(t.poll(), (false, vec![]));
        }
        assert!(!t.audio().listening);
        assert_eq!(
            t.watcher.status(),
            "Music: not music (its page is not a music site): Дивергент"
        );

        // Without a way to hear the sound it stays a film too.
        let mut t = Setup::new(Mode::Music, false);
        t.play(&[session("chrome.exe", "music", "Дивергент", "ok.ru")]);
        assert_eq!(t.poll(), (false, vec![]));
    }

    #[test]
    fn watcher_modes() {
        let mut t = Setup::new(Mode::Any, true);
        t.sound_now();
        t.play(&[session("vlc.exe", "video", "", "")]);
        assert!(t.poll().0);
        assert_eq!(t.watcher.status(), "Sound: has a beat");
        t.audio().rhythm = 0.1; // people talking: sound, but no steady beat
        assert!(!t.poll().0);
        assert_eq!(t.watcher.status(), "Sound: no steady beat");
        t.audio().rhythm = 0.25; // not enough to start dancing...
        assert!(!t.poll().0);
        t.audio().rhythm = 0.4;
        assert!(t.poll().0);
        assert!(t.watcher.steady());
        t.audio().rhythm = 0.25; // ...but enough to keep going
        assert!(t.poll().0);
        t.watcher.set_mode(Mode::Off);
        assert!(!t.poll().0);
        assert_eq!(t.watcher.status(), "Music: off");
        assert_eq!(t.watcher.mode(), Mode::Off);

        // Without a way to hear the sound, the list of playing apps decides alone.
        let mut t = Setup::new(Mode::Music, false);
        t.play(&[session("Spotify.exe", "", "", "")]);
        assert_eq!(t.poll(), (true, vec![]));
        assert!(t.watcher.status().ends_with("(own tempo)"));

        let mut t = Setup::new(Mode::Any, false);
        t.play(&[session("Spotify.exe", "", "", "")]);
        assert_eq!(t.poll(), (true, vec![]));
        assert_eq!(t.watcher.status(), "Music: Spotify.exe (own tempo)");
    }

    #[test]
    fn mode_names_are_read_and_written() {
        for mode in [Mode::Music, Mode::Any, Mode::Off] {
            assert_eq!(Mode::parse(mode.as_str()), mode);
        }
        assert_eq!(Mode::parse("nonsense"), Mode::Music);
    }

    #[test]
    fn watcher_reopens_the_sound_output_when_music_plays_but_nothing_is_heard() {
        let mut t = Setup::new(Mode::Music, true);
        t.play(&[session("Spotify.exe", "", "", "")]);
        t.poll();
        assert_eq!(t.audio().restarts, 0);
        t.now += 7.0;
        t.poll();
        t.poll();
        assert_eq!(t.audio().restarts, 1);
        t.now += 5.0;
        t.poll();
        assert_eq!(t.audio().restarts, 1);
        t.now += 2.0;
        t.poll();
        assert_eq!(t.audio().restarts, 2);

        // Heard music is left alone.
        for _ in 0..100 {
            t.now += 0.5;
            t.sound_now();
            t.poll();
        }
        assert_eq!(t.audio().restarts, 2);

        // And so is a sound output nobody listens to.
        t.watcher.set_mode(Mode::Off);
        t.now += 60.0;
        t.poll();
        t.now += 60.0;
        t.poll();
        assert_eq!(t.audio().restarts, 2);
    }

    #[test]
    fn watcher_reports_how_loud_the_music_is_next_to_its_usual_level() {
        let mut t = Setup::new(Mode::Music, true);
        t.play(&[session("Spotify.exe", "", "", "")]);
        t.audio().level = 0.1;
        for _ in 0..100 {
            t.now += 0.1;
            t.sound_now();
            t.poll();
        }
        assert!((t.heard().energy - 0.5).abs() < 0.02);

        t.audio().level = 0.2;
        t.now += 0.1;
        t.sound_now();
        assert!(t.heard().energy > 0.9);

        t.audio().level = 0.03;
        t.now += 0.1;
        assert!(t.heard().energy < 0.1);

        t.audio().level = 0.2;
        t.audio().rhythm = 0.1; // loud but without a clear beat: gentle moves
        t.now += 0.1;
        t.sound_now();
        let heard = t.heard();
        assert!(heard.playing);
        assert_eq!(heard.energy, 0.2);

        t.play(&[]);
        assert_eq!(
            t.heard(),
            Heard {
                playing: false,
                energy: 0.5,
                new_song: false
            }
        );
    }

    #[test]
    fn watcher_remembers_the_apps_chosen_to_always_dance_to() {
        let mut t = Setup::new(Mode::Music, true);
        t.sound_now();
        t.play(&[session("SomePlayer.exe", "", "Song", "")]);
        assert!(!t.poll().0);
        let app = t.watcher.app().to_string();
        t.watcher.set_always(&app, true);
        assert_eq!(t.watcher.always(), [String::from("someplayer.exe")]);
        t.sound_now();
        assert!(t.poll().0);
        t.watcher.set_always("SOMEPLAYER.EXE", true);
        assert_eq!(t.watcher.always().len(), 1);
        t.watcher.set_always(&app, false);
        assert!(t.watcher.always().is_empty());
        assert!(!t.poll().0);
    }

    #[test]
    fn a_new_song_is_told_once_when_the_text_of_what_plays_changes() {
        let mut t = Setup::new(Mode::Music, true);
        t.sound_now();
        t.play(&[session("Spotify.exe", "", "First", "Band")]);
        assert_eq!(
            t.heard(),
            Heard {
                playing: true,
                energy: 0.5,
                new_song: false
            }
        );
        assert!(!t.heard().new_song);

        t.play(&[session("Spotify.exe", "", "Second", "Band")]);
        assert!(t.heard().new_song);
        assert!(!t.heard().new_song);

        // A pause and going on with the same song is not a new song.
        t.play(&[]);
        assert!(!t.heard().playing);
        t.play(&[session("Spotify.exe", "", "Second", "Band")]);
        let heard = t.heard();
        assert!(heard.playing && !heard.new_song);

        // A film in between is not a song; the next real song is.
        t.play(&[session("chrome.exe", "music", "Film", "")]);
        let heard = t.heard();
        assert!(!heard.playing && !heard.new_song);
        t.play(&[session("Spotify.exe", "", "Third", "Band")]);
        assert!(t.heard().new_song);
    }

    #[test]
    fn the_sound_is_listened_to_only_while_it_can_matter() {
        let mut t = Setup::new(Mode::Music, true);
        t.poll();
        assert!(!t.audio().listening);
        assert_eq!(t.media.lock().unwrap().watching, None);

        t.play(&[session("chrome.exe", "music", "Film", "")]);
        t.poll();
        assert!(!t.audio().listening);

        t.play(&[session("Spotify.exe", "", "Song", "Band")]);
        t.poll();
        assert!(t.audio().listening);

        // The gap between two tracks doesn't switch it off and on.
        t.play(&[]);
        t.now += 3.0;
        t.poll();
        assert!(t.audio().listening);
        t.play(&[session("Spotify.exe", "", "Next", "Band")]);
        t.now += 3.0;
        t.poll();
        t.play(&[]);
        t.poll();
        t.now += 4.0;
        t.poll();
        assert!(t.audio().listening);
        assert_eq!(t.audio().switches, 1);
        t.now += 2.0;
        t.poll();
        assert!(!t.audio().listening);

        t.watcher.set_mode(Mode::Any);
        t.poll();
        assert!(t.audio().listening);

        t.watcher.set_mode(Mode::Off);
        t.poll();
        assert!(!t.audio().listening);
        assert_eq!(t.media.lock().unwrap().watching, Some(false));

        t.now += 6.0;
        t.watcher.set_mode(Mode::Music);
        t.poll();
        assert!(!t.audio().listening);
        assert_eq!(t.media.lock().unwrap().watching, Some(true));
    }

    #[test]
    fn the_list_is_judged_again_only_when_something_changed() {
        let mut t = Setup::new(Mode::Music, true);
        t.play(&[session("Spotify.exe", "", "Song", "Band")]);
        for _ in 0..50 {
            t.now += 0.05;
            t.poll();
        }
        assert_eq!(t.media.lock().unwrap().reads, 1);
        t.media.lock().unwrap().titles = vec![String::from("Spotify")];
        t.poll();
        t.poll();
        assert_eq!(t.media.lock().unwrap().reads, 2);
    }

    #[test]
    fn the_status_says_when_the_list_of_playing_media_cannot_be_read() {
        let mut t = Setup::new(Mode::Music, true);
        t.media.lock().unwrap().broken = true;
        t.poll();
        assert_eq!(
            t.watcher.status(),
            "Music: can't tell what is playing (no access)"
        );
        // The beat alone still works.
        t.watcher.set_mode(Mode::Any);
        t.sound_now();
        assert!(t.poll().0);
        assert_eq!(t.watcher.status(), "Sound: has a beat");
    }

    #[test]
    fn the_report_says_everything_the_watcher_sees() {
        let mut t = Setup::new(Mode::Music, true);
        t.watcher.set_always("SomePlayer.exe", true);
        let mut song = session("Spotify.exe", "music", "Song", "Band");
        song.album = String::from("LP");
        let mut paused = session("vlc.exe", "video", "Old film", "");
        paused.playing = false;
        t.play(&[
            session("chrome.exe", "music", "Дивергент", "Uploader"),
            song,
            paused,
        ]);
        t.media.lock().unwrap().titles = vec![
            String::from("Дивергент - Google Chrome"),
            String::from("Say \"hi\""),
        ];
        t.audio().level = 0.0123;
        t.audio().rhythm = 0.456;
        t.audio().last_sound = t.now - 0.25;
        t.poll();

        let report = t.watcher.report();
        let expected = [
            "dance to: music (music apps and music sites only)",
            "always dance to: someplayer.exe",
            "menu line: Music: Band - Song (following the beat)",
            "answer: dancing yes, music by the list of playing media yes, steady beat yes, energy 0.50",
            "list of playing media: works",
            "playing media (3):",
            "  1. app \"chrome.exe\", playing, kind \"music\", title \"Дивергент\", artist \"Uploader\", album \"\"",
            "     -> not music: its page is not a music site",
            "  2. app \"Spotify.exe\", playing, kind \"music\", title \"Song\", artist \"Band\", album \"LP\"",
            "     -> music: a music app",
            "  3. app \"vlc.exe\", not playing, kind \"video\", title \"Old film\", artist \"\", album \"\"",
            "     -> not music: the app says it is a video",
            "tracks remembered as judged: 1",
            "windows (2):",
            "  \"Дивергент - Google Chrome\"",
            "  \"Say \\\"hi\\\"\"",
            "sound output: listening (fake)",
            "  wanted now: yes",
            "  level 0.0123 (audible above 0.004), last audible sound 0.2 s ago (counts for 1.5 s)",
            "  steady beat 0.46 (starts at 0.3, stays down to 0.22)",
        ];
        let lines: Vec<&str> = report.lines().collect();
        assert!(lines[0].starts_with("clawdpet ") && lines[0].ends_with(" music report"));
        assert_eq!(lines[1..], expected, "\n{report}");
        assert!(report.ends_with('\n'));

        // Nothing heard yet, nothing working.
        let mut t = Setup::new(Mode::Off, false);
        t.media.lock().unwrap().broken = true;
        t.poll();
        let report = t.watcher.report();
        for line in [
            "dance to: off (never dance)",
            "always dance to: no app",
            "menu line: Music: off",
            "list of playing media: does not work: no access",
            "playing media (0):",
            "windows (0):",
            "sound output: does not work: fake",
            "  wanted now: no",
            "last audible sound never",
        ] {
            assert!(report.contains(line), "no {line:?} in\n{report}");
        }
    }

    #[test]
    fn the_watcher_of_the_real_system_hears_nothing_off_windows() {
        let mut watcher = MusicWatcher::system();
        watcher.start();
        let mut beats = vec![1.0];
        let heard = watcher.poll(1.0, &mut beats);
        watcher.stop();
        if cfg!(windows) {
            return;
        }
        assert_eq!(
            heard,
            Heard {
                playing: false,
                energy: 0.5,
                new_song: false
            }
        );
        assert!(beats.is_empty());
        assert_eq!(
            watcher.status(),
            "Music: can't tell what is playing (works on Windows only)"
        );
        assert_eq!(watcher.app(), "");
        assert!(watcher
            .report()
            .contains("sound output: does not work: works on Windows only"));
    }
}

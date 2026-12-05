//! Listens to what the computer itself is playing (WASAPI loopback of the
//! default sound output) on a thread of its own, and finds the beats in it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{Error, Result};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVE_FORMAT_PCM,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

use crate::beat::{to_mono, BeatTracker, SampleKind};
use crate::music::{Sound, SoundSource};

/// How often the sound that arrived is picked up.
const BUSY: Duration = Duration::from_millis(10);
/// The same while nothing arrives.
const IDLE: Duration = Duration::from_millis(50);
/// How much sound Windows keeps for us between two pick-ups, in units of 100 ns.
const BUFFER: i64 = 2_000_000;
/// Nothing arriving for this long means nothing is playing.
const GAP: Duration = Duration::from_millis(200);
/// Seconds of silence after which the beat finder remembers nothing.
const FORGET: f64 = 7.0;
/// How long to wait before opening the sound output again after it failed or broke off.
const RETRY_OPEN: Duration = Duration::from_secs(3);
const RETRY_BROKEN: Duration = Duration::from_millis(500);
/// How often to look whether the sound now goes to other speakers.
const CHECK_OUTPUT: Duration = Duration::from_secs(2);
/// The smoothed loudness above which sound counts as audible.
const AUDIBLE: f32 = 0.004;
const MAX_BEATS: usize = 64;
const MAX_PACKETS: usize = 256;

static SILENCE: [f32; 1024] = [0.0; 1024];

const NOT_STARTED: u8 = 0;
const OFF: u8 = 1;
const LISTENING: u8 = 2;
const FAILED: u8 = 3;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy)]
struct Orders {
    stop: bool,
    listen: bool,
    restart: bool,
}

struct Beats {
    strengths: [f32; MAX_BEATS],
    count: usize,
}

struct Shared {
    orders: Mutex<Orders>,
    wake: Condvar,
    state: AtomicU8,
    /// The bits of the `f32` loudness and steadiness the beat finder last gave.
    level: AtomicU32,
    rhythm: AtomicU32,
    /// Milliseconds from `began` to the last audible sound, plus one; 0 if there was none.
    last_sound: AtomicU64,
    beats: Mutex<Beats>,
    /// The format of the sound while listening, or what went wrong.
    note: Mutex<String>,
    began: Instant,
}

impl Shared {
    /// Sleep for `pause` while listening, or without end while switched off,
    /// and return early when the orders change. A restart is handed out once.
    fn rest(&self, pause: Duration, listening: bool) -> Orders {
        let until = Instant::now() + pause;
        let mut orders = lock(&self.orders);
        loop {
            if orders.stop || orders.restart || orders.listen != listening {
                break;
            }
            if listening {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                orders = match self.wake.wait_timeout(orders, left) {
                    Ok((orders, _)) => orders,
                    Err(poisoned) => poisoned.into_inner().0,
                };
            } else {
                orders = self
                    .wake
                    .wait(orders)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
        let seen = *orders;
        orders.restart = false;
        seen
    }

    fn order(&self, change: impl FnOnce(&mut Orders)) {
        change(&mut lock(&self.orders));
        self.wake.notify_all();
    }

    fn set_state(&self, state: u8, note: Option<String>) {
        if let Some(note) = note {
            *lock(&self.note) = note;
        }
        if state != LISTENING {
            self.level.store(0f32.to_bits(), Ordering::Relaxed);
            self.rhythm.store(0f32.to_bits(), Ordering::Relaxed);
            self.last_sound.store(0, Ordering::Relaxed);
            lock(&self.beats).count = 0;
        }
        self.state.store(state, Ordering::Relaxed);
    }

    fn fail(&self, what: &str, error: &Error) {
        let note = format!("{what}: {} (0x{:08X})", error.message(), error.code().0);
        self.set_state(FAILED, Some(note));
    }

    fn add_beats(&self, found: &[f32]) {
        let mut beats = lock(&self.beats);
        for &strength in found {
            if beats.count == MAX_BEATS {
                // Nobody took them for a long time: the oldest goes.
                beats.strengths.copy_within(1.., 0);
                beats.count -= 1;
            }
            let at = beats.count;
            beats.strengths[at] = strength;
            beats.count += 1;
        }
    }
}

/// How the sound output hands out its sound.
#[derive(Clone, Copy)]
struct Layout {
    kind: SampleKind,
    channels: usize,
    frame_bytes: usize,
    rate: u32,
}

impl Layout {
    /// Read the format Windows mixes all sound into. It may sit at any address, so it is copied out first.
    unsafe fn read(format: *const WAVEFORMATEX) -> Result<Layout> {
        let base = unsafe { format.read_unaligned() };
        let (tag, bits) = (base.wFormatTag as u32, base.wBitsPerSample);
        let (channels, frame_bytes, rate) = (
            base.nChannels as usize,
            base.nBlockAlign as usize,
            base.nSamplesPerSec,
        );
        let float = if tag == WAVE_FORMAT_EXTENSIBLE && base.cbSize >= 22 {
            let sub_format =
                unsafe { (format as *const WAVEFORMATEXTENSIBLE).read_unaligned() }.SubFormat;
            if sub_format == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                Some(true)
            } else if sub_format == KSDATAFORMAT_SUBTYPE_PCM {
                Some(false)
            } else {
                None
            }
        } else if tag == WAVE_FORMAT_IEEE_FLOAT {
            Some(true)
        } else if tag == WAVE_FORMAT_PCM {
            Some(false)
        } else {
            None
        };
        let kind = float.and_then(|float| SampleKind::of(float, bits));
        match kind {
            Some(kind) if channels > 0 && rate > 0 && frame_bytes == channels * kind.bytes() => {
                Ok(Layout { kind, channels, frame_bytes, rate })
            }
            _ => Err(Error::new(
                E_NOTIMPL,
                format!("a sound format this program can't read (kind {tag}, {bits} bits, {channels} channels)"),
            )),
        }
    }

    fn describe(&self) -> String {
        let numbers = match self.kind {
            SampleKind::Float32 | SampleKind::Float64 => "fractions",
            _ => "whole numbers",
        };
        format!(
            "{} Hz, {} channels, {}-bit {numbers}",
            self.rate,
            self.channels,
            self.kind.bytes() * 8
        )
    }
}

/// The sound output that Windows plays to unless an app chooses another, and
/// the name Windows knows it by.
unsafe fn default_output(devices: &IMMDeviceEnumerator) -> Result<(IMMDevice, Vec<u16>)> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let id = device.GetId()?;
        let name = if id.is_null() {
            Vec::new()
        } else {
            id.as_wide().to_vec()
        };
        CoTaskMemFree(Some(id.0 as *const c_void));
        Ok((device, name))
    }
}

/// What to do after a look at the sound that arrived.
enum Next {
    Sleep(Duration),
    /// The sound now goes to other speakers: open those.
    Reopen,
}

/// The open sound output, with the beat finder for its sound.
struct Capture {
    // In this order, because the parts are let go from the top down and
    // Windows wants the client let go last.
    packets: IAudioCaptureClient,
    client: IAudioClient,
    devices: IMMDeviceEnumerator,
    output: Vec<u16>,
    checked: Instant,
    layout: Layout,
    tracker: BeatTracker,
    last_data: Instant,
    /// Samples of silence already given to the beat finder in the present gap.
    silence_fed: u64,
}

impl Capture {
    fn open() -> Result<Capture> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (device, output) = default_output(&devices)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            if format.is_null() {
                return Err(Error::new(
                    E_NOTIMPL,
                    "Windows did not say what the sound format is",
                ));
            }
            let opened = Layout::read(format).and_then(|layout| {
                client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_LOOPBACK,
                        BUFFER,
                        0,
                        format,
                        None,
                    )
                    .map(|()| layout)
            });
            CoTaskMemFree(Some(format as *const c_void));
            let layout = opened?;
            let packets: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Capture {
                packets,
                client,
                devices,
                output,
                checked: Instant::now(),
                layout,
                tracker: BeatTracker::new(layout.rate),
                last_data: Instant::now(),
                silence_fed: 0,
            })
        }
    }

    /// Take in the sound that arrived; say how long to sleep before the next look.
    fn read(
        &mut self,
        shared: &Shared,
        samples: &mut Vec<f32>,
        found: &mut Vec<f32>,
    ) -> Result<Next> {
        let mut arrived = false;
        for _ in 0..MAX_PACKETS {
            if unsafe { self.packets.GetNextPacketSize() }? == 0 {
                break;
            }
            let mut data = std::ptr::null_mut();
            let (mut frames, mut flags) = (0u32, 0u32);
            unsafe {
                self.packets
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
            }?;
            let count = frames as usize;
            if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                samples.clear();
                samples.resize(count, 0.0);
            } else {
                // Windows promises `frames` whole frames at `data` until ReleaseBuffer.
                let bytes =
                    unsafe { std::slice::from_raw_parts(data, count * self.layout.frame_bytes) };
                to_mono(bytes, self.layout.kind, self.layout.channels, samples);
            }
            unsafe { self.packets.ReleaseBuffer(frames) }?;
            self.hear(shared, samples, found);
            arrived = true;
        }

        let now = Instant::now();
        if now.saturating_duration_since(self.checked) >= CHECK_OUTPUT {
            self.checked = now;
            // Sound sent to newly plugged-in headphones never reaches the
            // old speakers this is listening to.
            if unsafe { default_output(&self.devices) }.is_ok_and(|(_, name)| name != self.output) {
                return Ok(Next::Reopen);
            }
        }
        if arrived {
            self.last_data = now;
            self.silence_fed = 0;
            return Ok(Next::Sleep(BUSY));
        }
        let gap = now.saturating_duration_since(self.last_data);
        if gap < GAP {
            return Ok(Next::Sleep(BUSY));
        }
        // Loopback hands out nothing at all while nothing plays. That is
        // silence, and the beat finder is given it as such, until it has
        // forgotten everything it heard before.
        let due = (gap.as_secs_f64().min(FORGET) * self.layout.rate as f64) as u64;
        while self.silence_fed < due {
            let count = ((due - self.silence_fed) as usize).min(SILENCE.len());
            self.hear(shared, &SILENCE[..count], found);
            self.silence_fed += count as u64;
        }
        Ok(Next::Sleep(IDLE))
    }

    fn hear(&mut self, shared: &Shared, samples: &[f32], found: &mut Vec<f32>) {
        found.clear();
        self.tracker.feed(samples, found);
        if !found.is_empty() {
            shared.add_beats(found);
        }
        shared
            .level
            .store(self.tracker.level.to_bits(), Ordering::Relaxed);
        shared
            .rhythm
            .store(self.tracker.rhythm.to_bits(), Ordering::Relaxed);
        if self.tracker.level > AUDIBLE {
            let now = shared.began.elapsed().as_millis() as u64 + 1;
            shared.last_sound.store(now, Ordering::Relaxed);
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

fn run(shared: &Shared) {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut capture: Option<Capture> = None;
    let mut retry_at: Option<Instant> = None;
    let mut samples: Vec<f32> = Vec::with_capacity(4096);
    let mut found: Vec<f32> = Vec::with_capacity(16);
    let mut listening = false;
    let mut pause = Duration::ZERO;
    loop {
        let orders = shared.rest(pause, listening);
        if orders.stop {
            break;
        }
        if orders.restart || !orders.listen {
            capture = None;
            retry_at = None;
        }
        listening = orders.listen;
        if !listening {
            // `rest` now sleeps until listening is wanted again.
            shared.set_state(OFF, None);
            continue;
        }

        let now = Instant::now();
        if capture.is_none() {
            if let Some(left) = retry_at
                .map(|at| at.saturating_duration_since(now))
                .filter(|left| !left.is_zero())
            {
                pause = left;
                continue;
            }
            match Capture::open() {
                Ok(opened) => {
                    shared.set_state(LISTENING, Some(opened.layout.describe()));
                    capture = Some(opened);
                    retry_at = None;
                }
                Err(error) => {
                    shared.fail("could not open the sound output", &error);
                    retry_at = Some(now + RETRY_OPEN);
                    pause = RETRY_OPEN;
                    continue;
                }
            }
        }
        if let Some(open) = capture.as_mut() {
            match open.read(shared, &mut samples, &mut found) {
                Ok(Next::Sleep(next)) => pause = next,
                Ok(Next::Reopen) => {
                    capture = None;
                    shared.set_state(OFF, None);
                    pause = Duration::ZERO;
                }
                Err(error) => {
                    // Usually the speakers were unplugged or switched.
                    capture = None;
                    shared.fail("the sound output broke off", &error);
                    retry_at = Some(now + RETRY_BROKEN);
                    pause = RETRY_BROKEN;
                }
            }
        }
    }
    // Everything from COM has to be let go before COM itself.
    drop(capture);
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
}

/// The sound output as the watcher sees it.
pub struct Loopback {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Loopback {
    pub fn new() -> Loopback {
        Loopback {
            shared: Arc::new(Shared {
                orders: Mutex::new(Orders {
                    stop: false,
                    listen: false,
                    restart: false,
                }),
                wake: Condvar::new(),
                state: AtomicU8::new(NOT_STARTED),
                level: AtomicU32::new(0f32.to_bits()),
                rhythm: AtomicU32::new(0f32.to_bits()),
                last_sound: AtomicU64::new(0),
                beats: Mutex::new(Beats {
                    strengths: [0.0; MAX_BEATS],
                    count: 0,
                }),
                note: Mutex::new(String::new()),
                began: Instant::now(),
            }),
            thread: None,
        }
    }
}

impl Default for Loopback {
    fn default() -> Loopback {
        Loopback::new()
    }
}

impl SoundSource for Loopback {
    fn start(&mut self) {
        if self.thread.is_some() {
            return;
        }
        self.shared.order(|orders| {
            *orders = Orders {
                stop: false,
                listen: false,
                restart: false,
            }
        });
        self.shared.set_state(OFF, None);
        let shared = self.shared.clone();
        match thread::Builder::new()
            .name(String::from("clawdpet-sound"))
            .spawn(move || run(&shared))
        {
            Ok(thread) => self.thread = Some(thread),
            Err(error) => {
                self.shared.set_state(
                    FAILED,
                    Some(format!("could not start the thread that listens: {error}")),
                );
            }
        }
    }

    fn stop(&mut self) {
        self.shared.order(|orders| orders.stop = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
            self.shared.set_state(NOT_STARTED, None);
        }
    }

    fn restart(&mut self) {
        self.shared.order(|orders| orders.restart = true);
    }

    fn listen(&mut self, on: bool) {
        self.shared.order(|orders| orders.listen = on);
    }

    fn sound(&mut self, _now: f64) -> Sound {
        let shared = &self.shared;
        let quiet_for = match shared.last_sound.load(Ordering::Relaxed) {
            0 => f64::INFINITY,
            last => {
                (shared.began.elapsed().as_millis() as u64 + 1).saturating_sub(last) as f64 / 1000.0
            }
        };
        Sound {
            // Switched off or still opening is not broken: the pet waits for the first sound.
            available: matches!(shared.state.load(Ordering::Relaxed), OFF | LISTENING),
            quiet_for,
            level: f32::from_bits(shared.level.load(Ordering::Relaxed)),
            rhythm: f32::from_bits(shared.rhythm.load(Ordering::Relaxed)),
        }
    }

    fn take_beats(&mut self, beats: &mut Vec<f32>) {
        // The thread holds this lock only to add a beat; if it does right
        // now, the next poll takes them all.
        if let Ok(mut mine) = self.shared.beats.try_lock() {
            beats.extend_from_slice(&mine.strengths[..mine.count]);
            mine.count = 0;
        }
    }

    fn describe(&self) -> String {
        let note = lock(&self.shared.note).clone();
        match self.shared.state.load(Ordering::Relaxed) {
            NOT_STARTED => String::from("does not work: not started"),
            OFF if note.is_empty() => String::from("not listened to yet"),
            OFF => format!("switched off while not needed (last time: {note})"),
            LISTENING => format!("listened to ({note})"),
            _ => format!("does not work: {note}"),
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on a real Windows only: the thread opens the sound output, or says why not, and ends when asked.
    #[test]
    fn the_thread_listens_and_ends_promptly() {
        let mut sound = Loopback::new();
        assert!(!sound.sound(0.0).available);
        assert_eq!(sound.describe(), "does not work: not started");
        sound.start();
        sound.start();
        assert!(sound.sound(0.0).available);
        assert_eq!(sound.describe(), "not listened to yet");

        sound.listen(true);
        thread::sleep(Duration::from_millis(600));
        let state = sound.describe();
        println!("{state}, {:?}", sound.sound(0.0));
        // A machine without speakers can't be listened to, and has to say so.
        assert!(
            state.starts_with("listened to (")
                || state.starts_with("does not work: could not open"),
            "{state}"
        );
        assert_eq!(
            sound.sound(0.0).available,
            state.starts_with("listened to (")
        );
        let mut beats = Vec::new();
        sound.take_beats(&mut beats);

        sound.restart();
        thread::sleep(Duration::from_millis(300));
        sound.listen(false);
        thread::sleep(Duration::from_millis(300));
        assert!(
            sound
                .describe()
                .starts_with("switched off while not needed"),
            "{}",
            sound.describe()
        );
        assert_eq!(sound.sound(0.0).level, 0.0);

        sound.listen(true);
        let asked = Instant::now();
        sound.stop();
        assert!(asked.elapsed() < Duration::from_secs(2));
        assert!(!sound.sound(0.0).available);
        sound.stop();
    }

    #[test]
    fn beats_nobody_takes_do_not_pile_up() {
        let mut sound = Loopback::new();
        let many: Vec<f32> = (0..100).map(|number| number as f32).collect();
        sound.shared.add_beats(&many);
        let mut beats = Vec::new();
        sound.take_beats(&mut beats);
        assert_eq!(beats, many[100 - MAX_BEATS..]);
        sound.take_beats(&mut beats);
        assert_eq!(beats.len(), MAX_BEATS);
    }

    #[test]
    fn stopping_or_reopening_forgets_previous_sound_and_beats() {
        let mut sound = Loopback::new();
        for state in [OFF, FAILED, NOT_STARTED] {
            sound.shared.set_state(LISTENING, None);
            sound
                .shared
                .level
                .store(0.2f32.to_bits(), Ordering::Relaxed);
            sound
                .shared
                .rhythm
                .store(0.9f32.to_bits(), Ordering::Relaxed);
            sound.shared.last_sound.store(1, Ordering::Relaxed);
            sound.shared.add_beats(&[0.7, 0.8]);

            sound.shared.set_state(state, None);
            sound.shared.set_state(LISTENING, None);
            let heard = sound.sound(0.0);
            assert_eq!(heard.level, 0.0);
            assert_eq!(heard.rhythm, 0.0);
            assert!(heard.quiet_for.is_infinite());
            let mut beats = Vec::new();
            sound.take_beats(&mut beats);
            assert!(beats.is_empty());
        }
    }

    #[test]
    fn the_sound_format_is_read() {
        let mut wide = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: 6,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 48000 * 24,
                nBlockAlign: 24,
                wBitsPerSample: 32,
                cbSize: 22,
            },
            SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            ..Default::default()
        };
        let read = |format: &WAVEFORMATEXTENSIBLE| unsafe { Layout::read(&format.Format) };
        let layout = read(&wide).unwrap();
        assert_eq!(
            (
                layout.kind,
                layout.channels,
                layout.frame_bytes,
                layout.rate
            ),
            (SampleKind::Float32, 6, 24, 48000)
        );
        assert_eq!(layout.describe(), "48000 Hz, 6 channels, 32-bit fractions");

        wide.SubFormat = KSDATAFORMAT_SUBTYPE_PCM;
        assert_eq!(read(&wide).unwrap().kind, SampleKind::Int32);
        wide.SubFormat = MMDeviceEnumerator;
        assert!(read(&wide).is_err());

        let plain = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: 44100,
            nAvgBytesPerSec: 44100 * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let layout = unsafe { Layout::read(&plain) }.unwrap();
        assert_eq!(
            (layout.kind, layout.channels, layout.rate),
            (SampleKind::Int16, 2, 44100)
        );
        assert_eq!(
            layout.describe(),
            "44100 Hz, 2 channels, 16-bit whole numbers"
        );
        // A frame size that does not fit the sample size is not trusted.
        assert!(unsafe {
            Layout::read(&WAVEFORMATEX {
                nBlockAlign: 6,
                ..plain
            })
        }
        .is_err());
        assert!(unsafe {
            Layout::read(&WAVEFORMATEX {
                wFormatTag: 85,
                ..plain
            })
        }
        .is_err());
    }
}

//! Finds beats in a stream of sound: the moments it suddenly gets fuller.

use std::f64::consts::PI;

const FRAME: usize = 1024;
const HOP: usize = 512;
const BINS: usize = FRAME / 2 + 1;
/// Beats closer together than this (seconds) are one beat.
const MIN_GAP: f64 = 0.27;
const SILENCE: f64 = 0.002;
/// Loudness is followed in three bands; drums and bass carry the beat, so the
/// low band counts for most and the hissy top for least.
const EDGES: [f64; 4] = [0.0, 200.0, 2000.0, 8000.0];
const WEIGHTS: [f64; 3] = [2.0, 1.0, 0.5];
const PUNCHES: usize = 8;

/// The last `capacity` values, oldest first.
struct Ring {
    values: Vec<f64>,
    capacity: usize,
    next: usize,
}

impl Ring {
    fn new(capacity: usize) -> Ring {
        let capacity = capacity.max(1);
        Ring {
            values: Vec::with_capacity(capacity),
            capacity,
            next: 0,
        }
    }

    fn push(&mut self, value: f64) {
        if self.values.len() < self.capacity {
            self.values.push(value);
        } else {
            self.values[self.next] = value;
            self.next = (self.next + 1) % self.capacity;
        }
    }

    fn len(&self) -> usize {
        self.values.len()
    }

    fn clear(&mut self) {
        self.values.clear();
        self.next = 0;
    }

    fn oldest_first(&self) -> impl Iterator<Item = f64> + '_ {
        let (newer, older) = self.values.split_at(self.next);
        older.iter().chain(newer).copied()
    }
}

/// A 1024-point Fourier transform of real input, with its tables.
struct Fft {
    reversed: Vec<u16>,
    cos: Vec<f64>,
    sin: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
}

impl Fft {
    fn new() -> Fft {
        let bits = FRAME.trailing_zeros();
        let reversed = (0..FRAME)
            .map(|i| (i.reverse_bits() >> (usize::BITS - bits)) as u16)
            .collect();
        let angle = |k: usize| 2.0 * PI * k as f64 / FRAME as f64;
        Fft {
            reversed,
            cos: (0..FRAME / 2).map(|k| angle(k).cos()).collect(),
            sin: (0..FRAME / 2).map(|k| angle(k).sin()).collect(),
            re: vec![0.0; FRAME],
            im: vec![0.0; FRAME],
        }
    }

    /// Transform `frame * window`; the result is left in `re` and `im`.
    fn run(&mut self, frame: &[f32], window: &[f32]) {
        for i in 0..FRAME {
            self.re[self.reversed[i] as usize] = (frame[i] * window[i]) as f64;
        }
        self.im.fill(0.0);
        let (re, im) = (&mut self.re[..], &mut self.im[..]);
        let mut half = 1;
        while half < FRAME {
            let step = FRAME / (2 * half);
            for start in (0..FRAME).step_by(2 * half) {
                for k in 0..half {
                    let (c, s) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let turned_re = re[b] * c + im[b] * s;
                    let turned_im = im[b] * c - re[b] * s;
                    re[b] = re[a] - turned_re;
                    im[b] = im[a] - turned_im;
                    re[a] += turned_re;
                    im[a] += turned_im;
                }
            }
            half *= 2;
        }
    }
}

fn loudness(samples: &[f32]) -> f64 {
    let sum: f64 = samples.iter().map(|&s| s as f64 * s as f64).sum();
    (sum / samples.len() as f64).sqrt()
}

pub struct BeatTracker {
    /// Smoothed loudness of the sound, 0..1.
    pub level: f32,
    /// How steady the rhythm of the last seconds is: about 0.1-0.2 for speech,
    /// 0.4-0.9 for music with a beat.
    pub rhythm: f32,
    rate: f64,
    window: Vec<f32>,
    fft: Fft,
    /// The first spectrum bin of each band, and the end of the last one.
    bands: [usize; 4],
    frame: Vec<f32>,
    filled: usize,
    spectrum: Option<[f64; 3]>,
    /// The rises of the last 1.5 s, which set the bar a beat has to clear.
    history: Ring,
    /// The rises of the last 6 s, in which the rhythm is looked for.
    rises: Ring,
    scratch: Vec<f64>,
    recent: (f64, f64),
    time: f64,
    last_beat: f64,
    typical_rise: f64,
    punches: [f64; PUNCHES],
    punch_count: usize,
    punch_next: usize,
    frames: u32,
}

impl BeatTracker {
    pub fn new(rate: u32) -> BeatTracker {
        let rate = rate.max(1) as f64;
        let per_second = rate / HOP as f64;
        let window = (0..FRAME)
            .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / (FRAME - 1) as f64).cos()) as f32)
            .collect();
        let mut bands = [BINS; 4];
        for (edge, first) in EDGES.iter().zip(bands.iter_mut()) {
            *first = (0..BINS)
                .find(|&bin| bin as f64 * rate / FRAME as f64 >= *edge)
                .unwrap_or(BINS);
        }
        let rises = Ring::new((6.0 * per_second) as usize);
        BeatTracker {
            level: 0.0,
            rhythm: 0.0,
            rate,
            window,
            fft: Fft::new(),
            bands,
            frame: vec![0.0; FRAME],
            filled: 0,
            spectrum: None,
            history: Ring::new((1.5 * per_second) as usize),
            scratch: Vec::with_capacity(rises.capacity),
            rises,
            recent: (0.0, 0.0),
            time: 0.0,
            last_beat: -1.0,
            typical_rise: 0.0,
            punches: [0.0; PUNCHES],
            punch_count: 0,
            punch_next: 0,
            frames: 0,
        }
    }

    /// Seconds of sound taken in so far.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Forget everything heard, as if just made.
    pub fn reset(&mut self) {
        self.level = 0.0;
        self.rhythm = 0.0;
        self.filled = 0;
        self.spectrum = None;
        self.history.clear();
        self.rises.clear();
        self.recent = (0.0, 0.0);
        self.time = 0.0;
        self.last_beat = -1.0;
        self.typical_rise = 0.0;
        self.punch_count = 0;
        self.punch_next = 0;
        self.frames = 0;
    }

    /// Take mono samples in -1..1; push the strength of each beat found.
    ///
    /// A strength near 1 is an ordinary beat for this music; well above 1 is an accent.
    pub fn feed(&mut self, mut samples: &[f32], beats: &mut Vec<f32>) {
        while !samples.is_empty() {
            let take = (FRAME - self.filled).min(samples.len());
            self.frame[self.filled..self.filled + take].copy_from_slice(&samples[..take]);
            self.filled += take;
            samples = &samples[take..];
            if self.filled == FRAME {
                if let Some(strength) = self.step() {
                    beats.push(strength);
                }
                self.frame.copy_within(HOP.., 0);
                self.filled = FRAME - HOP;
            }
        }
    }

    /// Look at one full frame; return the strength of a beat if one landed.
    fn step(&mut self) -> Option<f32> {
        self.time += HOP as f64 / self.rate;
        let loud = loudness(&self.frame);
        self.level += (loud as f32 - self.level) * 0.2;
        // The window fades out the newest sound, so loudness is measured there directly.
        let punch = loudness(&self.frame[HOP..]);

        self.fft.run(&self.frame, &self.window);
        let mut spectrum = [0.0; 3];
        for (band, total) in spectrum.iter_mut().enumerate() {
            let bins = self.bands[band]..self.bands[band + 1];
            let power: f64 = bins
                .map(|bin| self.fft.re[bin].powi(2) + self.fft.im[bin].powi(2))
                .sum();
            *total = power.ln_1p();
        }
        let last = self.spectrum.replace(spectrum)?;
        let rise: f64 = (0..3)
            .map(|band| (spectrum[band] - last[band]).max(0.0) * WEIGHTS[band])
            .sum();

        let (before, peak) = self.recent;
        self.recent = (peak, rise);
        let mut beat = None;
        if self.history.len() >= 20 {
            let count = self.history.len() as f64;
            let mean = self.history.values.iter().sum::<f64>() / count;
            let spread = (self
                .history
                .values
                .iter()
                .map(|v| (v - mean).powi(2))
                .sum::<f64>()
                / count)
                .sqrt();
            // Quieter ticks between the beats (hi-hats) are left out.
            let threshold = (mean + 2.5 * spread + 0.5).max(0.6 * self.typical_rise);
            let is_peak = peak > threshold && peak >= before && peak > rise;
            if is_peak && self.time - self.last_beat >= MIN_GAP && loud > SILENCE {
                self.last_beat = self.time;
                if self.typical_rise == 0.0 {
                    self.typical_rise = peak;
                }
                self.typical_rise += (peak - self.typical_rise) * 0.15;
                self.punches[self.punch_next] = punch;
                self.punch_next = (self.punch_next + 1) % PUNCHES;
                self.punch_count = (self.punch_count + 1).min(PUNCHES);
                beat = Some((punch / self.usual_punch().max(1e-6)).min(3.0) as f32);
            }
        }
        self.history.push(peak);
        self.rises.push(rise);
        self.frames = self.frames.wrapping_add(1);
        if self.frames.is_multiple_of(32) {
            self.rhythm = self.steadiness() as f32;
        }
        // Let the bar drop back after a loud passage, so quiet parts still count.
        self.typical_rise *= 0.9995;
        beat
    }

    /// The median loudness of the last few beats.
    fn usual_punch(&self) -> f64 {
        let mut sorted = self.punches;
        let sorted = &mut sorted[..self.punch_count];
        sorted.sort_unstable_by(f64::total_cmp);
        let middle = sorted.len() / 2;
        if sorted.len() % 2 == 1 {
            sorted[middle]
        } else {
            (sorted[middle - 1] + sorted[middle]) / 2.0
        }
    }

    /// How strongly the loudness pattern repeats at some beat between 60 and 200 a minute.
    fn steadiness(&mut self) -> f64 {
        let count = self.rises.len();
        let per_second = self.rate / HOP as f64;
        if (count as f64) < 3.0 * per_second {
            return 0.0;
        }
        let mean = self.rises.values.iter().sum::<f64>() / count as f64;
        self.scratch.clear();
        self.scratch
            .extend(self.rises.oldest_first().map(|rise| rise - mean));
        let rises = &self.scratch[..];
        let power: f64 = rises.iter().map(|r| r * r).sum();
        if power <= 1e-9 {
            return 0.0;
        }
        let mut best: f64 = 0.0;
        for lag in (0.3 * per_second) as usize..=(per_second as usize).min(count - 1) {
            let matched: f64 = rises[lag..].iter().zip(rises).map(|(a, b)| a * b).sum();
            best = best.max(matched / power * count as f64 / (count - lag) as f64);
        }
        best
    }
}

/// How one sample is stored in the sound the system hands out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SampleKind {
    Float32,
    Float64,
    Int16,
    /// Three bytes a sample.
    Int24,
    Int32,
    /// One unsigned byte a sample, silence at 128.
    Uint8,
}

impl SampleKind {
    /// The kind for whole or fractional numbers of so many bits, if it is one this program reads.
    pub fn of(float: bool, bits: u16) -> Option<SampleKind> {
        match (float, bits) {
            (true, 32) => Some(SampleKind::Float32),
            (true, 64) => Some(SampleKind::Float64),
            (false, 8) => Some(SampleKind::Uint8),
            (false, 16) => Some(SampleKind::Int16),
            (false, 24) => Some(SampleKind::Int24),
            (false, 32) => Some(SampleKind::Int32),
            _ => None,
        }
    }

    pub fn bytes(self) -> usize {
        match self {
            SampleKind::Uint8 => 1,
            SampleKind::Int16 => 2,
            SampleKind::Int24 => 3,
            SampleKind::Float32 | SampleKind::Int32 => 4,
            SampleKind::Float64 => 8,
        }
    }

    fn read(self, bytes: &[u8]) -> f32 {
        match self {
            SampleKind::Float32 => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            SampleKind::Float64 => {
                let mut all = [0; 8];
                all.copy_from_slice(&bytes[..8]);
                f64::from_le_bytes(all) as f32
            }
            SampleKind::Int16 => i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32768.0,
            SampleKind::Int24 => {
                i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) as f32 / 2147483648.0
            }
            SampleKind::Int32 => {
                i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32 / 2147483648.0
            }
            SampleKind::Uint8 => (bytes[0] as f32 - 128.0) / 128.0,
        }
    }
}

/// Turn interleaved sound of any channel count into mono samples in -1..1,
/// replacing what is in `mono`. A cut-off last frame is left out.
pub fn to_mono(bytes: &[u8], kind: SampleKind, channels: usize, mono: &mut Vec<f32>) {
    mono.clear();
    let channels = channels.max(1);
    let size = kind.bytes();
    for frame in bytes.chunks_exact(size * channels) {
        let sum: f32 = frame
            .chunks_exact(size)
            .map(|sample| kind.read(sample))
            .sum();
        let value = sum / channels as f32;
        // A broken sample must not poison everything heard after it.
        mono.push(if value.is_finite() {
            value.clamp(-1.0, 1.0)
        } else {
            0.0
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44100;

    /// A small repeatable source of random numbers for the test sounds.
    struct Random(u64);

    impl Random {
        fn uniform(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn between(&mut self, low: f64, high: f64) -> f64 {
            low + (high - low) * self.uniform()
        }

        fn normal(&mut self) -> f64 {
            let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
            radius * (2.0 * PI * self.uniform()).cos()
        }
    }

    /// A kick drum on every beat with a quiet hi-hat between, over a held chord.
    fn drum_track(bpm: f64, loud_every: usize) -> Vec<f32> {
        let seconds = 12.0;
        let rate = RATE as f64;
        let mut random = Random(0x9E3779B97F4A7C15);
        let count = (seconds * rate) as usize;
        let mut out: Vec<f64> = (0..count)
            .map(|i| 0.08 * (2.0 * PI * 220.0 * i as f64 / rate).sin() + 0.01 * random.normal())
            .collect();
        let kick: Vec<f64> = (0..(0.25 * rate) as usize)
            .map(|i| {
                let k = i as f64 / rate;
                (2.0 * PI * (55.0 + 60.0 * (-k * 30.0).exp()) * k).sin() * (-k * 14.0).exp()
            })
            .collect();
        let hat: Vec<f64> = (0..(0.04 * rate) as usize)
            .map(|i| random.normal() * (-(i as f64 / rate) * 90.0).exp())
            .collect();
        let beat = 60.0 / bpm;
        for i in 0..((seconds - 0.3) / beat) as usize {
            let start = (i as f64 * beat * rate) as usize;
            let gain = if loud_every != 0 && i % loud_every == 0 {
                0.9
            } else {
                0.5
            };
            for (at, value) in kick.iter().enumerate() {
                out[start + at] += gain * value;
            }
            let off = ((i as f64 + 0.5) * beat * rate) as usize;
            for (at, value) in hat.iter().enumerate() {
                out[off + at] += 0.08 * value;
            }
        }
        out.into_iter().map(|v| v as f32).collect()
    }

    fn find_beats(samples: &[f32]) -> Vec<(f64, f32)> {
        let mut tracker = BeatTracker::new(RATE);
        let mut found = Vec::new();
        let mut beats = Vec::new();
        for chunk in samples.chunks(441) {
            beats.clear();
            tracker.feed(chunk, &mut beats);
            found.extend(beats.iter().map(|&strength| (tracker.time(), strength)));
        }
        found
    }

    fn median(mut values: Vec<f64>) -> f64 {
        values.sort_by(f64::total_cmp);
        let middle = values.len() / 2;
        if values.len() % 2 == 1 {
            values[middle]
        } else {
            (values[middle - 1] + values[middle]) / 2.0
        }
    }

    fn median_gap(beats: &[(f64, f32)]) -> f64 {
        median(beats.windows(2).map(|pair| pair[1].0 - pair[0].0).collect())
    }

    fn steadiness(samples: &[f32]) -> f32 {
        let mut tracker = BeatTracker::new(RATE);
        tracker.feed(samples, &mut Vec::new());
        tracker.rhythm
    }

    #[test]
    fn the_transform_matches_the_plain_sum() {
        let mut random = Random(7);
        let frame: Vec<f32> = (0..FRAME)
            .map(|_| random.between(-1.0, 1.0) as f32)
            .collect();
        let flat = vec![1.0f32; FRAME];
        let mut fft = Fft::new();
        fft.run(&frame, &flat);
        for bin in [0, 1, 2, 5, 100, 511, 512, 700, 1023] {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &sample) in frame.iter().enumerate() {
                let angle = -2.0 * PI * (bin * i) as f64 / FRAME as f64;
                re += sample as f64 * angle.cos();
                im += sample as f64 * angle.sin();
            }
            assert!(
                (fft.re[bin] - re).abs() < 1e-9,
                "bin {bin}: {} vs {re}",
                fft.re[bin]
            );
            assert!(
                (fft.im[bin] - im).abs() < 1e-9,
                "bin {bin}: {} vs {im}",
                fft.im[bin]
            );
        }
    }

    #[test]
    fn the_bands_split_at_200_2000_and_8000_hertz() {
        // Bins are 43.07 Hz apart at 44100: 200 Hz is first reached by bin 5.
        assert_eq!(BeatTracker::new(44100).bands, [0, 5, 47, 186]);
        assert_eq!(BeatTracker::new(48000).bands, [0, 5, 43, 171]);
        // A slow device has no sound above half its rate.
        assert_eq!(BeatTracker::new(8000).bands, [0, 26, 256, BINS]);
        let tracker = BeatTracker::new(44100);
        assert_eq!(
            (tracker.history.capacity, tracker.rises.capacity),
            (129, 516)
        );
    }

    #[test]
    fn beats_are_found_at_the_tempo_of_the_music() {
        for bpm in [100.0, 120.0, 128.0, 150.0, 174.0] {
            let beats = find_beats(&drum_track(bpm, 0));
            let gap = median_gap(&beats);
            assert!(
                (gap - 60.0 / bpm).abs() <= 0.02,
                "{bpm} bpm: median gap {gap}"
            );
            let expected = 12.0 * bpm / 60.0;
            assert!(
                (beats.len() as f64 - expected).abs() <= 0.15 * expected,
                "{bpm} bpm: {} beats",
                beats.len()
            );
        }
    }

    #[test]
    fn louder_beats_are_reported_as_stronger() {
        let beats = find_beats(&drum_track(120.0, 4));
        let strengths: Vec<f64> = beats[8..]
            .iter()
            .map(|&(_, strength)| strength as f64)
            .collect();
        assert!(strengths.iter().cloned().fold(0.0, f64::max) >= 1.5);
        let mut sorted = strengths.clone();
        sorted.sort_by(f64::total_cmp);
        assert!(sorted[sorted.len() / 2] < 1.2);
        assert!(strengths.iter().all(|&s| s <= 3.0));
    }

    #[test]
    fn music_has_a_steady_beat_and_talking_does_not() {
        assert!(steadiness(&drum_track(120.0, 0)) > 0.5);
        assert!(steadiness(&drum_track(96.0, 0)) > 0.5);

        // Talking, roughly: bursts of sound of uneven length with uneven gaps.
        for seed in [3, 4, 5] {
            let mut random = Random(seed);
            let rate = RATE as usize;
            let mut talk = vec![0.0f32; rate * 12];
            let mut at = 0;
            while at < talk.len() - rate {
                let length = (random.between(0.08, 0.35) * rate as f64) as usize;
                for i in 0..length {
                    let fade = 0.5 - 0.5 * (2.0 * PI * i as f64 / (length - 1) as f64).cos();
                    talk[at + i] = (0.2 * random.normal() * fade) as f32;
                }
                at += length + (random.between(0.02, 0.5) * rate as f64) as usize;
            }
            let rhythm = steadiness(&talk);
            assert!(rhythm < 0.25, "talking (seed {seed}) got {rhythm}");
            let noise: Vec<f32> = (0..rate * 12)
                .map(|_| (0.1 * random.normal()) as f32)
                .collect();
            let rhythm = steadiness(&noise);
            assert!(rhythm < 0.25, "noise (seed {seed}) got {rhythm}");
        }
    }

    #[test]
    fn silence_has_no_beats() {
        let mut tracker = BeatTracker::new(RATE);
        let mut beats = Vec::new();
        tracker.feed(&vec![0.0; RATE as usize * 3], &mut beats);
        assert!(beats.is_empty());
        assert_eq!(tracker.level, 0.0);
        assert_eq!(tracker.rhythm, 0.0);
    }

    #[test]
    fn the_size_of_the_pieces_fed_in_does_not_matter() {
        let track = drum_track(128.0, 4);
        let mut whole = BeatTracker::new(RATE);
        let mut expected = Vec::new();
        whole.feed(&track, &mut expected);
        for size in [1usize, 441, 480, 1024, 5000] {
            let mut tracker = BeatTracker::new(RATE);
            let mut beats = Vec::new();
            for chunk in track.chunks(size) {
                tracker.feed(chunk, &mut beats);
            }
            assert_eq!(beats, expected, "pieces of {size}");
            assert_eq!(tracker.rhythm, whole.rhythm);
        }
    }

    #[test]
    fn feeding_keeps_its_buffers_and_a_reset_starts_over() {
        let track = drum_track(120.0, 0);
        let mut tracker = BeatTracker::new(RATE);
        let mut first = Vec::new();
        tracker.feed(&track, &mut first);
        let sizes = |t: &BeatTracker| {
            (
                t.history.values.capacity(),
                t.rises.values.capacity(),
                t.scratch.capacity(),
            )
        };
        assert_eq!(sizes(&tracker), (129, 516, 516));
        assert!(tracker.rhythm > 0.5);

        tracker.reset();
        assert_eq!(
            (tracker.level, tracker.rhythm, tracker.time()),
            (0.0, 0.0, 0.0)
        );
        let mut again = Vec::new();
        tracker.feed(&track, &mut again);
        assert_eq!(again, first);
        assert_eq!(sizes(&tracker), (129, 516, 516));
    }

    #[test]
    fn sound_of_any_kind_is_mixed_down_to_mono() {
        let mut mono = vec![9.0];
        let floats: Vec<u8> = [0.5f32, -0.5, 1.0, 0.0, 0.25]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        to_mono(&floats, SampleKind::Float32, 2, &mut mono);
        assert_eq!(mono, [0.0, 0.5]);
        to_mono(&floats[..16], SampleKind::Float32, 1, &mut mono);
        assert_eq!(mono, [0.5, -0.5, 1.0, 0.0]);

        let ints: Vec<u8> = [16384i16, 0, -32768, -32768]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        to_mono(&ints, SampleKind::Int16, 2, &mut mono);
        assert_eq!(mono, [0.25, -1.0]);

        to_mono(&[0, 0, 0x40, 0, 0, 0xC0], SampleKind::Int24, 1, &mut mono);
        assert_eq!(mono, [0.5, -0.5]);
        to_mono(
            &0x4000_0000i32.to_le_bytes(),
            SampleKind::Int32,
            1,
            &mut mono,
        );
        assert_eq!(mono, [0.5]);
        to_mono(&[128, 255, 0, 64], SampleKind::Uint8, 4, &mut mono);
        assert_eq!(mono, [(0.0 + 127.0 / 128.0 - 1.0 - 0.5) / 4.0]);
        to_mono(&0.5f64.to_le_bytes(), SampleKind::Float64, 1, &mut mono);
        assert_eq!(mono, [0.5]);

        // Six channels, and a broken sample that must not spread.
        let wide: Vec<u8> = [
            0.6f32,
            0.6,
            0.0,
            0.0,
            0.0,
            0.0,
            f32::NAN,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
        to_mono(&wide, SampleKind::Float32, 6, &mut mono);
        assert!((mono[0] - 0.2).abs() < 1e-6);
        assert_eq!(mono[1], 0.0);
        to_mono(&[], SampleKind::Float32, 0, &mut mono);
        assert!(mono.is_empty());

        for (float, bits) in [
            (true, 32),
            (true, 64),
            (false, 8),
            (false, 16),
            (false, 24),
            (false, 32),
        ] {
            assert_eq!(
                SampleKind::of(float, bits).map(SampleKind::bytes),
                Some(bits as usize / 8)
            );
        }
        assert_eq!(SampleKind::of(true, 32), Some(SampleKind::Float32));
        assert_eq!(SampleKind::of(false, 32), Some(SampleKind::Int32));
        assert_eq!(SampleKind::of(true, 16), None);
        assert_eq!(SampleKind::of(false, 20), None);
    }

    /// Reads a 16-bit mono WAV file.
    fn read_wav(path: &std::path::Path) -> Option<(u32, Vec<f32>)> {
        let bytes = std::fs::read(path).ok()?;
        let (mut at, mut rate, mut channels) = (12, 0, 1);
        while at + 8 <= bytes.len() {
            let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
            let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
            match &bytes[at..at + 4] {
                b"fmt " => {
                    channels = u16::from_le_bytes([body[2], body[3]]) as usize;
                    rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
                }
                b"data" => {
                    let mut mono = Vec::new();
                    to_mono(body, SampleKind::Int16, channels, &mut mono);
                    return Some((rate, mono));
                }
                _ => {}
            }
            at += 8 + size + size % 2;
        }
        None
    }

    /// For comparing by hand with real recordings:
    /// `CLAWDPET_SOUNDS=/folder/with/wavs cargo test real_recordings -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_recordings() {
        let folder = std::env::var("CLAWDPET_SOUNDS")
            .expect("set CLAWDPET_SOUNDS to a folder of 16-bit WAV files");
        let mut paths: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        paths.retain(|path| path.extension().is_some_and(|e| e == "wav"));
        paths.sort();
        for path in paths {
            let Some((rate, samples)) = read_wav(&path) else {
                println!("{}: not a WAV file this test can read", path.display());
                continue;
            };
            let mut tracker = BeatTracker::new(rate);
            let (mut found, mut beats, mut best) = (Vec::new(), Vec::new(), 0.0f32);
            for chunk in samples.chunks(rate as usize / 100) {
                beats.clear();
                tracker.feed(chunk, &mut beats);
                found.extend(beats.iter().map(|&strength| (tracker.time(), strength)));
                best = best.max(tracker.rhythm);
            }
            let gap = if found.len() > 1 {
                median_gap(&found)
            } else {
                0.0
            };
            println!(
                "{:<28} {:5.1} s  beats {:3}  median gap {:.3} s ({:5.1} a minute)  rhythm {:.2} (highest {:.2})",
                path.file_name().unwrap().to_string_lossy(),
                samples.len() as f64 / rate as f64,
                found.len(),
                gap,
                if gap > 0.0 { 60.0 / gap } else { 0.0 },
                tracker.rhythm,
                best,
            );
        }
    }
}

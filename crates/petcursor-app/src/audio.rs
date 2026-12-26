use petcursor_core::state_machine::PetAction;
use petcursor_pack::{validate_relative_asset_path, LoadedPetPack, MAX_ENTRY_BYTES};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, warn};
use zip::ZipArchive;

/// Default idle duration after playback ends before dropping the OS audio output stream
/// and exiting the audio worker thread completely (zero audio threads/device locks at rest).
pub const DEFAULT_IDLE_RELEASE: Duration = Duration::from_secs(5);

/// Sample rate for zero-copyright pure-Rust synthesized pet sound effects.
pub const SYNTH_SAMPLE_RATE: u32 = 24_000;

/// Minimum interval between repeated triggers of the same sound cue to prevent distortion.
const CUE_COOLDOWN: Duration = Duration::from_millis(70);

/// Canonical pet interaction sound effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundCue {
    Pat,
    Purr,
    Meow,
    Roll,
    Fall,
}

impl SoundCue {
    #[cfg(test)]
    pub const ALL: [Self; 5] = [Self::Pat, Self::Purr, Self::Meow, Self::Roll, Self::Fall];

    /// Maps a semantic `PetAction` to its corresponding interaction sound cue.
    pub const fn from_action(action: PetAction) -> Option<Self> {
        match action {
            PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth => Some(Self::Pat),
            PetAction::Purr => Some(Self::Purr),
            PetAction::Meow => Some(Self::Meow),
            PetAction::Roll => Some(Self::Roll),
            PetAction::Fall => Some(Self::Fall),
            _ => None,
        }
    }

    /// Default `[sounds]` table key in `pack.toml`.
    pub const fn manifest_key(self) -> &'static str {
        match self {
            Self::Pat => "pat",
            Self::Purr => "purr",
            Self::Meow => "meow",
            Self::Roll => "roll",
            Self::Fall => "fall",
        }
    }
}

/// Decoded or synthesized audio payload sent to the on-demand playback worker.
#[derive(Debug, Clone)]
pub enum AudioPayload {
    EncodedBytes(Vec<u8>),
    MonoPcm { sample_rate: u32, samples: Vec<f32> },
}

enum WorkerCmd {
    Play { payload: AudioPayload, volume: f32 },
    Shutdown,
}

/// Platform playback backend invoked strictly inside the short-lived on-demand worker thread.
trait StreamBackend: 'static {
    fn open(&mut self) -> Result<(), String>;
    fn play(&mut self, payload: AudioPayload, volume: f32);
    fn is_playing(&mut self) -> bool;
    fn close(&mut self);
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct RodioStreamBackend {
    stream: Option<rodio::OutputStream>,
    handle: Option<rodio::OutputStreamHandle>,
    sinks: Vec<rodio::Sink>,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl RodioStreamBackend {
    fn new() -> Self {
        Self {
            stream: None,
            handle: None,
            sinks: Vec::new(),
        }
    }

    fn play_pcm(&mut self, sample_rate: u32, samples: Vec<f32>, volume: f32) {
        let Some(handle) = self.handle.as_ref() else {
            return;
        };
        match rodio::Sink::try_new(handle) {
            Ok(sink) => {
                sink.set_volume(volume.clamp(0.0, 1.0));
                sink.append(rodio::buffer::SamplesBuffer::new(1, sample_rate, samples));
                self.sinks.push(sink);
            }
            Err(err) => {
                warn!(error = %err, "failed to create rodio audio sink");
            }
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl StreamBackend for RodioStreamBackend {
    fn open(&mut self) -> Result<(), String> {
        let (stream, handle) = rodio::OutputStream::try_default()
            .map_err(|e| format!("failed to open default OS audio output stream: {e}"))?;
        self.stream = Some(stream);
        self.handle = Some(handle);
        debug!("opened on-demand rodio audio output stream");
        Ok(())
    }

    fn play(&mut self, payload: AudioPayload, volume: f32) {
        self.sinks.retain(|s| !s.empty());
        // Cap simultaneous overlapping sinks so rapid bursts stay clean.
        if self.sinks.len() >= 6 {
            if let Some(oldest) = self.sinks.first() {
                oldest.stop();
            }
            self.sinks.remove(0);
        }

        match payload {
            AudioPayload::EncodedBytes(bytes) => {
                let Some(handle) = self.handle.as_ref() else {
                    return;
                };
                match rodio::Decoder::new(std::io::Cursor::new(bytes)) {
                    Ok(source) => match rodio::Sink::try_new(handle) {
                        Ok(sink) => {
                            sink.set_volume(volume.clamp(0.0, 1.0));
                            sink.append(source);
                            self.sinks.push(sink);
                        }
                        Err(err) => {
                            warn!(error = %err, "failed to create audio sink for pack sound")
                        }
                    },
                    Err(err) => {
                        warn!(error = %err, "failed to decode custom pack sound; falling back to synth");
                        let (sr, samples) = synthesize_cue(SoundCue::Pat);
                        self.play_pcm(sr, samples, volume);
                    }
                }
            }
            AudioPayload::MonoPcm {
                sample_rate,
                samples,
            } => self.play_pcm(sample_rate, samples, volume),
        }
    }

    fn is_playing(&mut self) -> bool {
        self.sinks.retain(|s| !s.empty());
        !self.sinks.is_empty()
    }

    fn close(&mut self) {
        for sink in self.sinks.drain(..) {
            sink.stop();
        }
        self.handle = None;
        self.stream = None;
        debug!("released rodio audio output stream after idle timeout / stop");
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[derive(Default)]
struct NoopStreamBackend {
    playing_until: Option<Instant>,
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl StreamBackend for NoopStreamBackend {
    fn open(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn play(&mut self, _payload: AudioPayload, _volume: f32) {
        self.playing_until = Some(Instant::now() + Duration::from_millis(60));
    }

    fn is_playing(&mut self) -> bool {
        self.playing_until
            .is_some_and(|until| Instant::now() < until)
    }

    fn close(&mut self) {
        self.playing_until = None;
    }
}

struct ActiveWorker {
    tx: Sender<WorkerCmd>,
    join: Option<JoinHandle<()>>,
}

/// On-demand audio controller with strict idle auto-release.
///
/// When no sound has played for `idle_timeout` (default 5 seconds), the worker thread
/// drops the OS audio output stream and exits cleanly, leaving zero background audio
/// threads and zero open audio device handles until the next interaction sound occurs.
pub struct AudioController {
    enabled: bool,
    volume: f32,
    idle_timeout: Duration,
    last_played_per_cue: HashMap<SoundCue, Instant>,
    stream_active: Arc<AtomicBool>,
    worker: Option<ActiveWorker>,
    backend_factory: Arc<dyn Fn() -> Box<dyn StreamBackend> + Send + Sync>,
}

impl AudioController {
    pub fn new(enabled: bool, volume: f32) -> Self {
        Self::with_backend_factory(
            enabled,
            volume,
            DEFAULT_IDLE_RELEASE,
            Arc::new(default_backend),
        )
    }

    fn with_backend_factory(
        enabled: bool,
        volume: f32,
        idle_timeout: Duration,
        backend_factory: Arc<dyn Fn() -> Box<dyn StreamBackend> + Send + Sync>,
    ) -> Self {
        Self {
            enabled,
            volume: clamp_volume(volume),
            idle_timeout,
            last_played_per_cue: HashMap::new(),
            stream_active: Arc::new(AtomicBool::new(false)),
            worker: None,
            backend_factory,
        }
    }

    /// Returns `true` only while an OS audio output stream & playback worker thread are alive.
    #[cfg(test)]
    pub fn is_stream_active(&self) -> bool {
        self.stream_active.load(Ordering::Acquire)
    }

    pub fn update_settings(&mut self, enabled: bool, volume: f32) {
        self.enabled = enabled;
        self.volume = clamp_volume(volume);
        if !self.enabled || self.volume <= 0.001 {
            self.release_now();
        }
    }

    /// Plays the interaction sound associated with `action` if sound is enabled and not rate-limited.
    pub fn play_for_action(&mut self, action: PetAction, pack: Option<&LoadedPetPack>) -> bool {
        if !self.enabled || self.volume <= 0.001 {
            return false;
        }
        let Some(cue) = SoundCue::from_action(action) else {
            return false;
        };

        let now = Instant::now();
        if let Some(&prev) = self.last_played_per_cue.get(&cue) {
            if now.saturating_duration_since(prev) < CUE_COOLDOWN {
                return false;
            }
        }
        self.last_played_per_cue.insert(cue, now);

        let payload = resolve_sound_payload(action, cue, pack);
        self.dispatch_payload(payload, self.volume)
    }

    /// Auditions a specific action's sound from the settings window regardless of cooldown,
    /// using the configured volume (with a gentle floor if volume is 0 so test clicks stay audible).
    pub fn audition_action(&mut self, action: PetAction, pack: Option<&LoadedPetPack>) -> bool {
        let Some(cue) = SoundCue::from_action(action) else {
            return false;
        };
        let audition_volume = if self.volume <= 0.01 {
            0.5
        } else {
            self.volume
        };
        let payload = resolve_sound_payload(action, cue, pack);
        self.dispatch_payload(payload, audition_volume)
    }

    /// Immediately stops playback, drops the OS audio stream, and joins the worker thread.
    pub fn release_now(&mut self) {
        if let Some(mut w) = self.worker.take() {
            let _ = w.tx.send(WorkerCmd::Shutdown);
            if let Some(handle) = w.join.take() {
                let _ = handle.join();
            }
        }
        self.stream_active.store(false, Ordering::Release);
    }

    fn dispatch_payload(&mut self, payload: AudioPayload, volume: f32) -> bool {
        self.reap_finished_worker();

        if let Some(worker) = self.worker.as_ref() {
            if worker
                .tx
                .send(WorkerCmd::Play {
                    payload: payload.clone(),
                    volume,
                })
                .is_ok()
            {
                return true;
            }
            // Worker exited right between check and send; fall through to spawn a fresh one.
            self.reap_finished_worker();
        }

        self.spawn_worker_and_play(payload, volume)
    }

    fn spawn_worker_and_play(&mut self, payload: AudioPayload, volume: f32) -> bool {
        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let stream_active = Arc::clone(&self.stream_active);
        let idle_timeout = self.idle_timeout;
        let factory = Arc::clone(&self.backend_factory);

        if tx.send(WorkerCmd::Play { payload, volume }).is_err() {
            return false;
        }

        stream_active.store(true, Ordering::Release);
        match thread::Builder::new()
            .name("petcursor-audio".to_string())
            .spawn(move || {
                run_audio_worker(rx, idle_timeout, stream_active, factory);
            }) {
            Ok(join) => {
                self.worker = Some(ActiveWorker {
                    tx,
                    join: Some(join),
                });
                true
            }
            Err(err) => {
                self.stream_active.store(false, Ordering::Release);
                warn!(error = %err, "failed to spawn on-demand audio worker thread");
                false
            }
        }
    }

    fn reap_finished_worker(&mut self) {
        let finished = self
            .worker
            .as_ref()
            .is_some_and(|w| w.join.as_ref().is_some_and(JoinHandle::is_finished));
        if finished {
            if let Some(mut w) = self.worker.take() {
                if let Some(handle) = w.join.take() {
                    let _ = handle.join();
                }
            }
        }
    }
}

impl Drop for AudioController {
    fn drop(&mut self) {
        self.release_now();
    }
}

fn default_backend() -> Box<dyn StreamBackend> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        Box::new(RodioStreamBackend::new())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Box::new(NoopStreamBackend::default())
    }
}

fn run_audio_worker(
    rx: mpsc::Receiver<WorkerCmd>,
    idle_timeout: Duration,
    stream_active: Arc<AtomicBool>,
    factory: Arc<dyn Fn() -> Box<dyn StreamBackend> + Send + Sync>,
) {
    let mut backend = factory();
    if let Err(err) = backend.open() {
        warn!(error = %err, "audio output unavailable; skipping playback");
        stream_active.store(false, Ordering::Release);
        return;
    }

    let mut idle_since: Option<Instant> = None;
    let poll_step = idle_timeout
        .min(Duration::from_millis(120))
        .max(Duration::from_millis(10));

    loop {
        match rx.recv_timeout(poll_step) {
            Ok(WorkerCmd::Play { payload, volume }) => {
                backend.play(payload, volume);
                idle_since = None;
            }
            Ok(WorkerCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                break;
            }
            Err(RecvTimeoutError::Timeout) => {
                if backend.is_playing() {
                    idle_since = None;
                } else {
                    let started_idle = *idle_since.get_or_insert_with(Instant::now);
                    if started_idle.elapsed() >= idle_timeout {
                        break;
                    }
                }
            }
        }
    }

    backend.close();
    stream_active.store(false, Ordering::Release);
}

#[inline]
fn clamp_volume(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.7
    }
}

/// Resolves custom pack audio for `action`/`cue` when present on disk or in a `.petpack` archive,
/// falling back seamlessly to our zero-copyright pure-Rust synthesizer.
pub fn resolve_sound_payload(
    action: PetAction,
    cue: SoundCue,
    pack: Option<&LoadedPetPack>,
) -> AudioPayload {
    if let Some(pack) = pack {
        if let Some(bytes) = load_pack_sound_bytes(pack, action, cue) {
            return AudioPayload::EncodedBytes(bytes);
        }
    }
    let (sample_rate, samples) = synthesize_cue(cue);
    AudioPayload::MonoPcm {
        sample_rate,
        samples,
    }
}

fn load_pack_sound_bytes(
    pack: &LoadedPetPack,
    action: PetAction,
    cue: SoundCue,
) -> Option<Vec<u8>> {
    let source_path = pack.source_path.as_deref()?;
    let sound_key = pack
        .clips
        .get(&action)
        .and_then(|clip| clip.sound.as_deref())
        .unwrap_or_else(|| cue.manifest_key());
    let rel_path = pack.manifest.sounds.get(sound_key)?;
    validate_relative_asset_path(rel_path).ok()?;

    if source_path.is_dir() {
        read_sound_from_dir(source_path, rel_path)
    } else if source_path.is_file() {
        read_sound_from_archive(source_path, rel_path)
    } else {
        None
    }
}

fn read_sound_from_dir(pack_dir: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let canonical_root = fs::canonicalize(pack_dir).ok()?;
    let candidate = canonical_root.join(rel_path);
    let canonical = fs::canonicalize(candidate).ok()?;
    if !canonical.starts_with(&canonical_root) {
        return None;
    }
    let file = fs::File::open(canonical).ok()?;
    let mut limited = file.take(MAX_ENTRY_BYTES + 1);
    let mut buf = Vec::new();
    limited.read_to_end(&mut buf).ok()?;
    if (buf.len() as u64) > MAX_ENTRY_BYTES || buf.is_empty() {
        return None;
    }
    Some(buf)
}

fn read_sound_from_archive(archive_path: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let file = fs::File::open(archive_path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let normalized = rel_path
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/");

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).ok()?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().trim_start_matches("./");
        let matched = name == normalized
            || name
                .strip_suffix(&format!("/{normalized}"))
                .is_some_and(|prefix| !prefix.contains('/'));
        if matched {
            let mut limited = (&mut entry).take(MAX_ENTRY_BYTES + 1);
            let mut buf = Vec::new();
            limited.read_to_end(&mut buf).ok()?;
            if (buf.len() as u64) > MAX_ENTRY_BYTES || buf.is_empty() {
                return None;
            }
            return Some(buf);
        }
    }
    None
}

/// Synthesizes gentle, zero-copyright, cute interaction sound effects in pure Rust.
/// Returns `(sample_rate, mono_f32_samples)` strictly bounded within `[-0.85, 0.85]`.
pub fn synthesize_cue(cue: SoundCue) -> (u32, Vec<f32>) {
    let sr = SYNTH_SAMPLE_RATE;
    let samples = match cue {
        SoundCue::Pat => synth_pat(sr),
        SoundCue::Purr => synth_purr(sr),
        SoundCue::Meow => synth_meow(sr),
        SoundCue::Roll => synth_roll(sr),
        SoundCue::Fall => synth_fall(sr),
    };
    (sr, samples)
}

/// Soft cushioned paw tap (~75 ms): warm low thump + subtle velvet puff.
fn synth_pat(sr: u32) -> Vec<f32> {
    let dur = 0.075_f32;
    let len = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(len);
    let mut phase = 0.0_f32;
    let mut lcg: u32 = 0x9E37_79B9;
    let mut lp_noise = 0.0_f32;

    for i in 0..len {
        let t = i as f32 / sr as f32;
        let u = t / dur;
        let freq = 185.0 * (-u * 2.2).exp() + 72.0;
        phase += TAU * freq / sr as f32;

        // Deterministic gentle filtered noise puff for soft paw pad texture.
        lcg = lcg.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let white = ((lcg >> 16) as f32 / 32768.0) - 1.0;
        lp_noise += 0.14 * (white - lp_noise);

        let attack = (u * 16.0).min(1.0);
        let decay = (-u * 6.0).exp();
        let env = attack * decay;
        let s = (phase.sin() * 0.42 + lp_noise * 0.14) * env;
        out.push(s.clamp(-0.7, 0.7));
    }
    out
}

/// Cozy warm cat purr (~420 ms): 26 Hz gentle amplitude-modulated low harmonic rumble.
fn synth_purr(sr: u32) -> Vec<f32> {
    let dur = 0.42_f32;
    let len = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(len);

    for i in 0..len {
        let t = i as f32 / sr as f32;
        let u = t / dur;
        let fade_in = (u / 0.18).min(1.0);
        let fade_out = ((1.0 - u) / 0.24).min(1.0);
        let env = smooth_window(fade_in) * smooth_window(fade_out);

        let flutter = 0.58 + 0.42 * (TAU * 26.0 * t).sin();
        let base = (TAU * 108.0 * t).sin() * 0.55
            + (TAU * 162.0 * t).sin() * 0.28
            + (TAU * 216.0 * t).sin() * 0.14;
        let s = base * flutter * env * 0.36;
        out.push(s.clamp(-0.7, 0.7));
    }
    out
}

/// Cute soft kitty meow (~310 ms): melodic rising-then-falling pitch curve with gentle harmonics.
fn synth_meow(sr: u32) -> Vec<f32> {
    let dur = 0.31_f32;
    let len = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(len);
    let mut phase = 0.0_f32;

    for i in 0..len {
        let t = i as f32 / sr as f32;
        let u = t / dur;

        // Pitch contour: rises from 520 Hz up to ~770 Hz at u=0.35, then glides gently down to 470 Hz.
        let arch = if u < 0.35 {
            let k = u / 0.35;
            520.0 + 250.0 * smooth_window(k)
        } else {
            let k = (u - 0.35) / 0.65;
            770.0 - 300.0 * smooth_window(k)
        };
        let vibrato = 1.0 + 0.015 * (TAU * 19.0 * t).sin();
        let freq = arch * vibrato;
        phase += TAU * freq / sr as f32;

        let attack = smooth_window((u / 0.12).min(1.0));
        let release = smooth_window(((1.0 - u) / 0.28).min(1.0));
        let env = attack * release;

        let tone = phase.sin() * 0.62 + (phase * 2.0).sin() * 0.24 + (phase * 3.0).sin() * 0.09;
        let s = tone * env * 0.36;
        out.push(s.clamp(-0.7, 0.7));
    }
    out
}

/// Playful light tumble / roll (~210 ms): two bouncy soft marimba-like notes.
fn synth_roll(sr: u32) -> Vec<f32> {
    let dur = 0.21_f32;
    let len = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(len);
    let mut phase = 0.0_f32;

    for i in 0..len {
        let t = i as f32 / sr as f32;
        let u = t / dur;
        let freq = if u < 0.45 {
            390.0 + 150.0 * (u / 0.45)
        } else {
            540.0 - 80.0 * ((u - 0.45) / 0.55)
        };
        phase += TAU * freq / sr as f32;

        let bounce = 0.75 + 0.25 * (TAU * 9.5 * t).sin();
        let env = smooth_window((u / 0.08).min(1.0)) * (-u * 3.4).exp();
        let s = (phase.sin() * 0.7 + (phase * 2.0).sin() * 0.18) * bounce * env * 0.38;
        out.push(s.clamp(-0.7, 0.7));
    }
    out
}

/// Gentle comical bonk / dizzy wobble (~290 ms): descending soft tone with light wobble.
fn synth_fall(sr: u32) -> Vec<f32> {
    let dur = 0.29_f32;
    let len = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(len);
    let mut phase = 0.0_f32;

    for i in 0..len {
        let t = i as f32 / sr as f32;
        let u = t / dur;
        let base_freq = 440.0 * (-u * 1.15).exp() + 145.0;
        let wobble = 1.0 + 0.06 * (TAU * 16.0 * t).sin();
        phase += TAU * (base_freq * wobble) / sr as f32;

        let env = smooth_window((u / 0.06).min(1.0)) * smooth_window(((1.0 - u) / 0.25).min(1.0));
        let s = (phase.sin() * 0.68 + (phase * 2.0).sin() * 0.16) * env * 0.38;
        out.push(s.clamp(-0.7, 0.7));
    }
    out
}

#[inline]
fn smooth_window(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct MockBackend {
        opens: Arc<AtomicUsize>,
        plays: Arc<AtomicUsize>,
        closes: Arc<AtomicUsize>,
        busy_until: Option<Instant>,
    }

    impl StreamBackend for MockBackend {
        fn open(&mut self) -> Result<(), String> {
            self.opens.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn play(&mut self, _payload: AudioPayload, _volume: f32) {
            self.plays.fetch_add(1, Ordering::SeqCst);
            self.busy_until = Some(Instant::now() + Duration::from_millis(20));
        }

        fn is_playing(&mut self) -> bool {
            self.busy_until.is_some_and(|t| Instant::now() < t)
        }

        fn close(&mut self) {
            self.closes.fetch_add(1, Ordering::SeqCst);
            self.busy_until = None;
        }
    }

    #[test]
    fn synthesized_cues_are_non_empty_finite_and_softly_bounded() {
        for cue in SoundCue::ALL {
            let (sr, samples) = synthesize_cue(cue);
            assert_eq!(sr, SYNTH_SAMPLE_RATE);
            assert!(samples.len() > 1000, "{cue:?} should have audible duration");
            let mut peak = 0.0_f32;
            for &s in &samples {
                assert!(s.is_finite(), "{cue:?} emitted NaN/Inf sample");
                peak = peak.max(s.abs());
            }
            assert!(peak > 0.05 && peak <= 0.75, "{cue:?} peak={peak}");
        }
    }

    #[test]
    fn audio_controller_opens_on_demand_and_auto_releases_stream_after_idle_timeout() {
        let opens = Arc::new(AtomicUsize::new(0));
        let plays = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));

        let o = Arc::clone(&opens);
        let p = Arc::clone(&plays);
        let c = Arc::clone(&closes);
        let factory = Arc::new(move || -> Box<dyn StreamBackend> {
            Box::new(MockBackend {
                opens: Arc::clone(&o),
                plays: Arc::clone(&p),
                closes: Arc::clone(&c),
                busy_until: None,
            })
        });

        let mut ctrl =
            AudioController::with_backend_factory(true, 0.8, Duration::from_millis(45), factory);

        // Zero audio threads / streams before first playback.
        assert!(!ctrl.is_stream_active());
        assert_eq!(opens.load(Ordering::SeqCst), 0);

        // Triggering an interaction sound opens the stream on demand.
        assert!(ctrl.play_for_action(PetAction::PawLeft, None));
        assert!(ctrl.is_stream_active());

        // Immediate repeat of the same cue is rate-limited by cooldown.
        assert!(!ctrl.play_for_action(PetAction::PawRight, None));

        // Wait past playback + idle timeout -> stream must drop and worker thread must exit.
        for _ in 0..40 {
            if !ctrl.is_stream_active() {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(
            !ctrl.is_stream_active(),
            "audio stream must auto-release after idle timeout"
        );
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert_eq!(plays.load(Ordering::SeqCst), 1);
        assert_eq!(closes.load(Ordering::SeqCst), 1);

        // Next sound seamlessly re-acquires a fresh stream on demand.
        assert!(ctrl.play_for_action(PetAction::Meow, None));
        assert!(ctrl.is_stream_active());

        // Muting immediately releases the stream without waiting for idle timeout.
        ctrl.update_settings(false, 0.8);
        assert!(!ctrl.is_stream_active());
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        assert_eq!(closes.load(Ordering::SeqCst), 2);

        // Muted play_for_action does not open any stream.
        assert!(!ctrl.play_for_action(PetAction::Purr, None));
        assert!(!ctrl.is_stream_active());
        assert_eq!(opens.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn custom_pack_sound_file_takes_priority_over_synthesized_fallback() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sounds_dir = dir.path().join("sounds");
        fs::create_dir_all(&sounds_dir).expect("mkdir sounds");
        let custom_bytes = b"RIFF_FAKE_WAV_PAYLOAD".to_vec();
        fs::write(sounds_dir.join("pat.wav"), &custom_bytes).expect("write wav");

        let mut pack = petcursor_pack::builtin_pack(petcursor_pack::BUILTIN_BLACK_CAT_ID)
            .expect("builtin pack");
        pack.source_path = Some(dir.path().to_path_buf());
        pack.manifest
            .sounds
            .insert("pat".to_string(), "sounds/pat.wav".to_string());

        match resolve_sound_payload(PetAction::PawLeft, SoundCue::Pat, Some(&pack)) {
            AudioPayload::EncodedBytes(bytes) => assert_eq!(bytes, custom_bytes),
            other => panic!("expected custom EncodedBytes, got {other:?}"),
        }

        // Unspecified sound key falls back to pure-Rust synth.
        match resolve_sound_payload(PetAction::Meow, SoundCue::Meow, Some(&pack)) {
            AudioPayload::MonoPcm {
                sample_rate,
                samples,
            } => {
                assert_eq!(sample_rate, SYNTH_SAMPLE_RATE);
                assert!(!samples.is_empty());
            }
            other => panic!("expected synth MonoPcm fallback, got {other:?}"),
        }
    }
}

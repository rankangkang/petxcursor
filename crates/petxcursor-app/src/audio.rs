use petxcursor_core::state_machine::PetAction;
use petxcursor_pack::{
    LoadedPetPack, BUILTIN_BLACK_CAT_ID, BUILTIN_CALICO_CAT_ID, BUILTIN_ORANGE_CAT_ID,
    BUILTIN_PIDAN_ID, BUILTIN_TUXEDO_CAT_ID,
};
use rodio::buffer::SamplesBuffer;
use rodio::source::Source;
use rodio::{Decoder, OutputStream, Sink};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::io::Cursor;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, warn};

const SAMPLE_RATE: u32 = 44_100;
const DEFAULT_IDLE_RELEASE_TIMEOUT: Duration = Duration::from_secs(5);
const SLEEP_LOOP_MAX_DURATION: Duration = Duration::from_secs(14);
const WORKER_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundCue {
    Meow,
    Purr,
    Paw,
    Tap,
    Roll,
    Alert,
    Wake,
    Rub,
    Drop,
    Sleep,
}

impl SoundCue {
    pub fn from_action(action: PetAction) -> Option<Self> {
        match action {
            PetAction::Meow => Some(Self::Meow),
            PetAction::Purr => Some(Self::Purr),
            PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth => Some(Self::Paw),
            PetAction::Roll => Some(Self::Roll),
            PetAction::Fall => Some(Self::Alert),
            PetAction::Wake | PetAction::Stretch => Some(Self::Wake),
            PetAction::Drag => Some(Self::Rub),
            PetAction::Sleep => Some(Self::Sleep),
            PetAction::Idle
            | PetAction::Walk
            | PetAction::Run
            | PetAction::Sit
            | PetAction::Loading
            | PetAction::LieDown => None,
        }
    }

    pub fn from_audition_action(action: PetAction) -> Self {
        Self::from_action(action).unwrap_or(Self::Tap)
    }

    pub fn pack_key(self) -> &'static str {
        match self {
            Self::Meow => "meow",
            Self::Purr => "purr",
            Self::Paw => "paw",
            Self::Tap => "tap",
            Self::Roll => "roll",
            Self::Alert => "alert",
            Self::Wake => "wake",
            Self::Rub => "rub",
            Self::Drop => "drop",
            Self::Sleep => "sleep",
        }
    }

    pub fn cooldown(self) -> Duration {
        match self {
            Self::Meow => Duration::from_millis(450),
            Self::Purr => Duration::from_millis(650),
            Self::Paw => Duration::from_millis(140),
            Self::Tap => Duration::from_millis(120),
            Self::Roll => Duration::from_millis(280),
            Self::Alert => Duration::from_millis(550),
            Self::Wake => Duration::from_millis(500),
            Self::Rub => Duration::from_millis(160),
            Self::Drop => Duration::from_millis(220),
            Self::Sleep => Duration::from_millis(900),
        }
    }
}

/// Coat-based vocal pitch multiplier matching the procedural showcase.
pub fn coat_pitch_multiplier(pack_id: &str) -> f32 {
    match pack_id {
        BUILTIN_BLACK_CAT_ID => 1.06,
        BUILTIN_ORANGE_CAT_ID => 0.88,
        BUILTIN_TUXEDO_CAT_ID => 1.02,
        BUILTIN_CALICO_CAT_ID => 0.96,
        BUILTIN_PIDAN_ID => 1.04,
        _ => 1.0,
    }
}

/// Returns `true` when the active pack uses dog/Shiba vocal cues (`皮蛋`).
#[inline]
pub fn is_shiba_pack(pack_id: &str) -> bool {
    pack_id == BUILTIN_PIDAN_ID
}

#[derive(Debug, Clone)]
pub enum AudioPayload {
    WavBytes(Arc<[u8]>),
    SynthPcm(Arc<[f32]>),
}

enum AudioCommand {
    Play {
        payload: AudioPayload,
        volume: f32,
        pitch_mult: f32,
    },
    SyncLoops {
        purr: bool,
        roll: bool,
        sleep: bool,
        is_dog: bool,
        volume: f32,
        pitch_mult: f32,
    },
    StopAll,
    Shutdown,
}

trait AudioBackend {
    fn play(&mut self, payload: AudioPayload, volume: f32, pitch_mult: f32);
    fn sync_loops(
        &mut self,
        purr: bool,
        roll: bool,
        sleep: bool,
        is_dog: bool,
        volume: f32,
        pitch_mult: f32,
    );
    fn step_loops(&mut self, dt_secs: f32);
    fn is_playing(&mut self) -> bool;
    fn stop_all(&mut self);
}

struct LoopSlot {
    sink: Sink,
    active: bool,
    gain: f32,
    target_volume: f32,
    fade_in_secs: f32,
    fade_out_secs: f32,
    started_at: Instant,
    max_duration: Option<Duration>,
}

struct RodioBackend {
    _stream: OutputStream,
    handle: rodio::OutputStreamHandle,
    active_sinks: Vec<Sink>,
    purr_loop: Option<LoopSlot>,
    roll_loop: Option<LoopSlot>,
    sleep_loop: Option<LoopSlot>,
    loop_pitch: f32,
    loop_is_dog: bool,
}

impl RodioBackend {
    fn open() -> Result<Self, String> {
        let (stream, handle) = OutputStream::try_default()
            .map_err(|err| format!("failed to open default audio output: {err}"))?;
        Ok(Self {
            _stream: stream,
            handle,
            active_sinks: Vec::new(),
            purr_loop: None,
            roll_loop: None,
            sleep_loop: None,
            loop_pitch: 1.0,
            loop_is_dog: false,
        })
    }

    fn prune_finished(&mut self) {
        self.active_sinks.retain(|sink| !sink.empty());
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_single_loop(
        handle: &rodio::OutputStreamHandle,
        slot: &mut Option<LoopSlot>,
        want_active: bool,
        volume: f32,
        pitch_mult: f32,
        fade_in_secs: f32,
        fade_out_secs: f32,
        max_duration: Option<Duration>,
        make_pcm: fn(f32) -> Vec<f32>,
    ) {
        if want_active {
            if let Some(existing) = slot.as_mut() {
                existing.active = true;
                existing.target_volume = volume;
            } else if let Ok(sink) = Sink::try_new(handle) {
                let pcm = make_pcm(pitch_mult);
                let src = SamplesBuffer::new(1, SAMPLE_RATE, pcm).repeat_infinite();
                sink.set_volume(0.001);
                sink.append(src);
                *slot = Some(LoopSlot {
                    sink,
                    active: true,
                    gain: 0.001,
                    target_volume: volume,
                    fade_in_secs,
                    fade_out_secs,
                    started_at: Instant::now(),
                    max_duration,
                });
            }
        } else if let Some(existing) = slot.as_mut() {
            existing.active = false;
        }
    }

    fn step_single_loop(slot: &mut Option<LoopSlot>, dt_secs: f32) {
        let Some(s) = slot.as_mut() else {
            return;
        };
        let expired = s
            .max_duration
            .is_some_and(|limit| s.started_at.elapsed() >= limit);
        if s.active && !expired {
            let step = dt_secs / s.fade_in_secs.max(0.02);
            s.gain = (s.gain + step).min(1.0);
            s.sink
                .set_volume((s.gain * s.target_volume).clamp(0.0, 1.0));
        } else {
            let step = dt_secs / s.fade_out_secs.max(0.02);
            s.gain = (s.gain - step).max(0.0);
            if s.gain <= 0.002 {
                s.sink.stop();
                *slot = None;
            } else {
                s.sink
                    .set_volume((s.gain * s.target_volume).clamp(0.0, 1.0));
            }
        }
    }
}

impl AudioBackend for RodioBackend {
    fn play(&mut self, payload: AudioPayload, volume: f32, pitch_mult: f32) {
        self.prune_finished();
        let sink = match Sink::try_new(&self.handle) {
            Ok(sink) => sink,
            Err(err) => {
                warn!(error = %err, "failed to create audio sink");
                return;
            }
        };
        sink.set_volume(volume.clamp(0.0, 1.0));
        let speed = pitch_mult.clamp(0.5, 2.0);
        match payload {
            AudioPayload::WavBytes(bytes) => {
                let cursor = Cursor::new(bytes.to_vec());
                match Decoder::new(cursor) {
                    Ok(source) => {
                        if (speed - 1.0).abs() > 0.005 {
                            sink.append(source.speed(speed));
                        } else {
                            sink.append(source);
                        }
                    }
                    Err(err) => {
                        warn!(error = %err, "failed to decode pack wav audio");
                        return;
                    }
                }
            }
            AudioPayload::SynthPcm(samples) => {
                let source = SamplesBuffer::new(1, SAMPLE_RATE, samples.to_vec());
                sink.append(source);
            }
        }
        self.active_sinks.push(sink);
    }

    fn sync_loops(
        &mut self,
        purr: bool,
        roll: bool,
        sleep: bool,
        is_dog: bool,
        volume: f32,
        pitch_mult: f32,
    ) {
        if (pitch_mult - self.loop_pitch).abs() > 0.03 || is_dog != self.loop_is_dog {
            // Coat or species changed while loops were running: drop active slots to restart cleanly.
            if let Some(s) = self.purr_loop.take() {
                s.sink.stop();
            }
            if let Some(s) = self.roll_loop.take() {
                s.sink.stop();
            }
            if let Some(s) = self.sleep_loop.take() {
                s.sink.stop();
            }
            self.loop_pitch = pitch_mult;
            self.loop_is_dog = is_dog;
        }
        Self::sync_single_loop(
            &self.handle,
            &mut self.purr_loop,
            purr,
            volume * if is_dog { 0.58 } else { 0.65 },
            pitch_mult,
            0.35,
            0.60,
            None,
            if is_dog {
                synthesize_pant_loop
            } else {
                synthesize_purr_loop
            },
        );
        Self::sync_single_loop(
            &self.handle,
            &mut self.roll_loop,
            roll,
            volume * 0.55,
            pitch_mult,
            0.08,
            0.12,
            None,
            synthesize_roll_loop,
        );
        Self::sync_single_loop(
            &self.handle,
            &mut self.sleep_loop,
            sleep,
            volume * 0.45,
            pitch_mult,
            1.20,
            1.60,
            Some(SLEEP_LOOP_MAX_DURATION),
            if is_dog {
                synthesize_dog_sleep_loop
            } else {
                synthesize_sleep_loop
            },
        );
    }

    fn step_loops(&mut self, dt_secs: f32) {
        Self::step_single_loop(&mut self.purr_loop, dt_secs);
        Self::step_single_loop(&mut self.roll_loop, dt_secs);
        Self::step_single_loop(&mut self.sleep_loop, dt_secs);
    }

    fn is_playing(&mut self) -> bool {
        self.prune_finished();
        !self.active_sinks.is_empty()
            || self.purr_loop.is_some()
            || self.roll_loop.is_some()
            || self.sleep_loop.is_some()
    }

    fn stop_all(&mut self) {
        for sink in self.active_sinks.drain(..) {
            sink.stop();
        }
        if let Some(s) = self.purr_loop.take() {
            s.sink.stop();
        }
        if let Some(s) = self.roll_loop.take() {
            s.sink.stop();
        }
        if let Some(s) = self.sleep_loop.take() {
            s.sink.stop();
        }
    }
}

type BackendFactory = Arc<dyn Fn() -> Result<Box<dyn AudioBackend>, String> + Send + Sync>;

struct ActiveWorker {
    tx: Sender<AudioCommand>,
    join: JoinHandle<()>,
}

/// On-demand desktop audio controller with coat-pitched voices, seamless continuous
/// loops (`purr`, `roll`, `sleep`), and automatic stream release after 5 s of silence.
pub struct AudioController {
    enabled: bool,
    volume: f32,
    idle_timeout: Duration,
    last_played: HashMap<SoundCue, Instant>,
    worker: Option<ActiveWorker>,
    backend_factory: BackendFactory,
    rng_state: u32,
    loops_active: (bool, bool, bool, bool),
}

impl AudioController {
    pub fn new(enabled: bool, volume: f32) -> Self {
        Self::with_backend_factory(
            enabled,
            volume,
            DEFAULT_IDLE_RELEASE_TIMEOUT,
            Arc::new(|| RodioBackend::open().map(|b| Box::new(b) as Box<dyn AudioBackend>)),
        )
    }

    fn with_backend_factory(
        enabled: bool,
        volume: f32,
        idle_timeout: Duration,
        backend_factory: BackendFactory,
    ) -> Self {
        Self {
            enabled,
            volume: volume.clamp(0.0, 1.0),
            idle_timeout,
            last_played: HashMap::new(),
            worker: None,
            backend_factory,
            rng_state: 0x5EED_CAFE,
            loops_active: (false, false, false, false),
        }
    }

    fn next_jitter(&mut self, half_span: f32) -> f32 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let unit = ((self.rng_state >> 9) as f32) / ((1u32 << 23) as f32);
        1.0 + (unit * 2.0 - 1.0) * half_span
    }

    pub fn update_settings(&mut self, enabled: bool, volume: f32) {
        self.enabled = enabled;
        self.volume = volume.clamp(0.0, 1.0);
        if !self.enabled || self.volume <= 0.001 {
            self.loops_active = (false, false, false, false);
            if let Some(worker) = self.worker.as_ref() {
                let _ = worker.tx.send(AudioCommand::StopAll);
            }
        }
    }

    pub fn play_for_action(&mut self, action: PetAction, pack: Option<&LoadedPetPack>) -> bool {
        let Some(cue) = SoundCue::from_action(action) else {
            return false;
        };
        self.play_cue(cue, pack, false)
    }

    pub fn play_meow(&mut self, loud: f32, pack: Option<&LoadedPetPack>) -> bool {
        if !self.enabled || self.volume <= 0.001 {
            return false;
        }
        let now = Instant::now();
        if let Some(prev) = self.last_played.get(&SoundCue::Meow) {
            if now.duration_since(*prev) < SoundCue::Meow.cooldown() {
                return false;
            }
        }
        self.last_played.insert(SoundCue::Meow, now);

        let coat_pitch = pack.map_or(1.0, |p| coat_pitch_multiplier(p.id()));
        let is_dog = pack.is_some_and(|p| is_shiba_pack(p.id()));
        let pitch_mult = coat_pitch * self.next_jitter(0.08);
        let payload = load_pack_sound_bytes(pack, "meow")
            .map(AudioPayload::WavBytes)
            .unwrap_or_else(|| {
                let pcm = if is_dog {
                    synthesize_bark(pitch_mult, loud)
                } else {
                    synthesize_meow(pitch_mult, loud)
                };
                AudioPayload::SynthPcm(Arc::from(pcm))
            });
        let vol = (self.volume * (0.78 + 0.22 * loud.clamp(0.0, 1.0))).clamp(0.0, 1.0);
        self.dispatch_command(AudioCommand::Play {
            payload,
            volume: vol,
            pitch_mult,
        })
    }

    pub fn play_named_cue(&mut self, cue: SoundCue, pack: Option<&LoadedPetPack>) -> bool {
        self.play_cue(cue, pack, false)
    }

    pub fn audition_action(&mut self, action: PetAction, pack: Option<&LoadedPetPack>) -> bool {
        let cue = SoundCue::from_audition_action(action);
        self.play_cue(cue, pack, true)
    }

    /// Synchronize continuous procedural audio loops (`purr`, `roll`, `sleep`).
    /// Never opens an audio stream when all loops are inactive.
    pub fn sync_loops(
        &mut self,
        purr: bool,
        roll: bool,
        sleep: bool,
        pack: Option<&LoadedPetPack>,
    ) {
        let is_dog = pack.is_some_and(|p| is_shiba_pack(p.id()));
        let want = if self.enabled && self.volume > 0.001 {
            (purr, roll, sleep, is_dog)
        } else {
            (false, false, false, is_dog)
        };
        if want == self.loops_active {
            return;
        }
        let was_any = self.loops_active.0 || self.loops_active.1 || self.loops_active.2;
        self.loops_active = want;
        let want_any = want.0 || want.1 || want.2;
        if !want_any && !was_any {
            return;
        }
        if !want_any && self.worker.is_none() {
            return;
        }

        let pitch_mult = pack.map_or(1.0, |p| coat_pitch_multiplier(p.id()));
        self.dispatch_command(AudioCommand::SyncLoops {
            purr: want.0,
            roll: want.1,
            sleep: want.2,
            is_dog: want.3,
            volume: self.volume,
            pitch_mult,
        });
    }

    fn play_cue(
        &mut self,
        cue: SoundCue,
        pack: Option<&LoadedPetPack>,
        bypass_cooldown: bool,
    ) -> bool {
        if !self.enabled || self.volume <= 0.001 {
            return false;
        }
        let now = Instant::now();
        if !bypass_cooldown {
            if let Some(prev) = self.last_played.get(&cue) {
                if now.duration_since(*prev) < cue.cooldown() {
                    return false;
                }
            }
        }
        self.last_played.insert(cue, now);

        let coat_pitch = pack.map_or(1.0, |p| coat_pitch_multiplier(p.id()));
        let pitch_mult = coat_pitch * self.next_jitter(0.06);
        let payload = self.resolve_payload(cue, pack, pitch_mult);
        self.dispatch_command(AudioCommand::Play {
            payload,
            volume: self.volume,
            pitch_mult,
        })
    }

    fn dispatch_command(&mut self, cmd: AudioCommand) -> bool {
        if let Some(worker) = self.worker.as_ref() {
            if worker.tx.send(cmd).is_ok() {
                return true;
            }
            if let Some(old) = self.worker.take() {
                let _ = old.join.join();
            }
            // Worker already exited on idle timeout; cannot reuse moved `cmd` unless reconstructed.
            return false;
        }

        let worker = self.spawn_worker();
        let sent = worker.tx.send(cmd).is_ok();
        self.worker = Some(worker);
        sent
    }

    fn resolve_payload(
        &self,
        cue: SoundCue,
        pack: Option<&LoadedPetPack>,
        pitch_mult: f32,
    ) -> AudioPayload {
        if let Some(bytes) = load_pack_sound_bytes(pack, cue.pack_key()) {
            return AudioPayload::WavBytes(bytes);
        }
        let is_dog = pack.is_some_and(|p| is_shiba_pack(p.id()));
        let pcm = if is_dog {
            synthesize_dog_cue_pitched(cue, pitch_mult)
        } else {
            synthesize_cue_pitched(cue, pitch_mult)
        };
        AudioPayload::SynthPcm(Arc::from(pcm))
    }

    fn spawn_worker(&self) -> ActiveWorker {
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        let idle_timeout = self.idle_timeout;
        let factory = Arc::clone(&self.backend_factory);
        let join = thread::Builder::new()
            .name("petxcursor-audio".to_string())
            .spawn(move || audio_worker_loop(rx, idle_timeout, factory))
            .expect("spawn petxcursor-audio worker thread");
        ActiveWorker { tx, join }
    }

    pub fn release_now(&mut self) {
        self.shutdown();
    }

    pub fn shutdown(&mut self) {
        self.loops_active = (false, false, false, false);
        if let Some(worker) = self.worker.take() {
            let _ = worker.tx.send(AudioCommand::Shutdown);
            let _ = worker.join.join();
        }
    }
}

impl Drop for AudioController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn load_pack_sound_bytes(pack: Option<&LoadedPetPack>, key: &str) -> Option<Arc<[u8]>> {
    let pack = pack?;
    let rel = pack.manifest.sounds.get(key)?;
    let root = pack.source_path.as_ref()?;
    if root.is_dir() {
        let bytes = std::fs::read(root.join(rel)).ok()?;
        if !bytes.is_empty() {
            return Some(Arc::from(bytes));
        }
    }
    None
}

fn audio_worker_loop(
    rx: Receiver<AudioCommand>,
    idle_timeout: Duration,
    backend_factory: BackendFactory,
) {
    let mut backend = match backend_factory() {
        Ok(b) => {
            debug!("opened on-demand audio output stream");
            b
        }
        Err(err) => {
            warn!(error = %err, "audio output unavailable; silently skipping cues");
            return;
        }
    };

    let mut idle_since: Option<Instant> = None;
    let mut last_tick = Instant::now();

    loop {
        let poll = WORKER_POLL_INTERVAL.min(idle_timeout / 4 + Duration::from_millis(5));
        let cmd = rx.recv_timeout(poll);
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32().min(0.1);
        last_tick = now;

        match cmd {
            Ok(AudioCommand::Play {
                payload,
                volume,
                pitch_mult,
            }) => {
                backend.play(payload, volume, pitch_mult);
                idle_since = None;
            }
            Ok(AudioCommand::SyncLoops {
                purr,
                roll,
                sleep,
                is_dog,
                volume,
                pitch_mult,
            }) => {
                backend.sync_loops(purr, roll, sleep, is_dog, volume, pitch_mult);
                if purr || roll || sleep {
                    idle_since = None;
                }
            }
            Ok(AudioCommand::StopAll) => {
                backend.stop_all();
                idle_since = Some(Instant::now());
            }
            Ok(AudioCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                backend.stop_all();
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        backend.step_loops(dt);

        if backend.is_playing() {
            idle_since = None;
        } else {
            let started_idle = idle_since.get_or_insert_with(Instant::now);
            if started_idle.elapsed() >= idle_timeout {
                debug!("releasing idle audio output stream");
                break;
            }
        }
    }
}

/// Deterministic, pleasant procedural cat sound synthesizer (44.1 kHz mono f32)
/// with coat-pitch scaling.
pub fn synthesize_cue_pitched(cue: SoundCue, pitch_mult: f32) -> Vec<f32> {
    let p = pitch_mult.clamp(0.65, 1.5);
    match cue {
        SoundCue::Meow => synthesize_meow(p, 0.5),
        SoundCue::Purr => synthesize_purr_burst(p),
        SoundCue::Paw => synthesize_paw(p),
        SoundCue::Tap => synthesize_tap(p),
        SoundCue::Roll => synthesize_roll_burst(p),
        SoundCue::Alert => synthesize_alert(p),
        SoundCue::Wake => synthesize_wake(p),
        SoundCue::Rub => synthesize_rub(p),
        SoundCue::Drop => synthesize_drop(p),
        SoundCue::Sleep => synthesize_sleep_sigh(p),
    }
}

#[cfg(test)]
pub fn synthesize_cue(cue: SoundCue) -> Vec<f32> {
    synthesize_cue_pitched(cue, 1.0)
}

fn synthesize_meow(pitch_mult: f32, loud: f32) -> Vec<f32> {
    let l = loud.clamp(0.0, 1.0);
    let dur = 0.24 + 0.12 * l;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let u = i as f32 / total as f32;
        let env = (u / 0.12).min(1.0) * ((1.0 - u) / 0.28).min(1.0);
        let base_freq = if u < 0.38 {
            (480.0 + 300.0 * (u / 0.38)) * pitch_mult
        } else {
            (780.0 - (240.0 + 70.0 * l) * ((u - 0.38) / 0.62)) * pitch_mult
        };
        let vib = 1.0 + 0.018 * (2.0 * PI * 6.5 * t).sin();
        phase += 2.0 * PI * base_freq * vib / SAMPLE_RATE as f32;
        let body = 0.62 * phase.sin() + 0.28 * (2.0 * phase).sin() + 0.10 * (3.0 * phase).sin();
        out.push(body * env * (0.38 + 0.10 * l));
    }
    out
}

fn synthesize_purr_burst(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.38_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let u = i as f32 / total as f32;
        let env = (u / 0.18).min(1.0) * ((1.0 - u) / 0.25).min(1.0);
        let flutter = 0.55 + 0.45 * (2.0 * PI * 24.0 * pitch_mult * t).sin();
        let warm = 0.7 * (2.0 * PI * 86.0 * pitch_mult * t).sin()
            + 0.3 * (2.0 * PI * 172.0 * pitch_mult * t).sin();
        out.push(warm * flutter * env * 0.34);
    }
    out
}

fn synthesize_purr_loop(pitch_mult: f32) -> Vec<f32> {
    // Seamless 1.0 s cycle (integer periods for 24 Hz flutter and 84 Hz carrier)
    let total = SAMPLE_RATE as usize;
    let mut out = Vec::with_capacity(total);
    let flutter_hz = (24.0 * pitch_mult).round().max(16.0);
    let carrier_hz = (84.0 * pitch_mult).round().max(60.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let breath = 0.78 + 0.22 * (2.0 * PI * 1.0 * t).sin();
        let flutter = 0.55 + 0.45 * (2.0 * PI * flutter_hz * t).sin();
        let warm = 0.68 * (2.0 * PI * carrier_hz * t).sin()
            + 0.24 * (2.0 * PI * (carrier_hz * 2.0) * t).sin()
            + 0.08 * (2.0 * PI * (carrier_hz * 3.0) * t).sin();
        out.push(warm * flutter * breath * 0.30);
    }
    out
}

fn synthesize_roll_loop(pitch_mult: f32) -> Vec<f32> {
    // Seamless 0.5 s soft padded tumble whoosh
    let total = (SAMPLE_RATE / 2) as usize;
    let mut out = Vec::with_capacity(total);
    let base_hz = (150.0 * pitch_mult).round().max(100.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let pulse = 0.55 + 0.45 * (2.0 * PI * 4.0 * t).sin();
        let body =
            0.65 * (2.0 * PI * base_hz * t).sin() + 0.35 * (2.0 * PI * (base_hz * 1.5) * t).sin();
        out.push(body * pulse * 0.24);
    }
    out
}

fn synthesize_sleep_loop(pitch_mult: f32) -> Vec<f32> {
    // Seamless 2.0 s soft slow sleepy purr-breath
    let total = (SAMPLE_RATE * 2) as usize;
    let mut out = Vec::with_capacity(total);
    let base_hz = (74.0 * pitch_mult).round().max(52.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let inhale = (0.5 - 0.5 * (2.0 * PI * 0.5 * t).cos()).powf(1.4);
        let purr = 0.65 + 0.35 * (2.0 * PI * 19.0 * t).sin();
        let tone = (2.0 * PI * base_hz * t).sin();
        out.push(tone * purr * inhale * 0.22);
    }
    out
}

fn synthesize_paw(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.085_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (1.0 - u).powf(2.1);
        let freq = (320.0 - 165.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.36);
    }
    out
}

fn synthesize_tap(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.065_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (1.0 - u).powf(2.4);
        let freq = (520.0 + 180.0 * (1.0 - u)) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.30);
    }
    out
}

fn synthesize_roll_burst(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.14_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.18).min(1.0) * (1.0 - u).powf(1.6);
        let freq = (240.0 + 280.0 * (PI * u).sin()) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.32);
    }
    out
}

fn synthesize_alert(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.18_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.08).min(1.0) * (1.0 - u).powf(1.5);
        let freq = (420.0 + 420.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push((0.75 * phase.sin() + 0.25 * (2.0 * phase).sin()) * env * 0.34);
    }
    out
}

fn synthesize_wake(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.20_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.14).min(1.0) * (1.0 - u).powf(1.4);
        let freq = (360.0 + 240.0 * u * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.32);
    }
    out
}

fn synthesize_rub(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.11_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.2).min(1.0) * (1.0 - u).powf(1.8);
        let freq = (260.0 + 180.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.28);
    }
    out
}

fn synthesize_drop(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.12_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (1.0 - u).powf(2.2);
        let freq = (280.0 - 150.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.34);
    }
    out
}

fn synthesize_sleep_sigh(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.26_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.22).min(1.0) * (1.0 - u).powf(1.6);
        let freq = (220.0 - 80.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.22);
    }
    out
}

/// Deterministic procedural Shiba/dog sound synthesizer (44.1 kHz mono f32) for `皮蛋` (`builtin-pidan`).
pub fn synthesize_dog_cue_pitched(cue: SoundCue, pitch_mult: f32) -> Vec<f32> {
    let p = pitch_mult.clamp(0.65, 1.5);
    match cue {
        SoundCue::Meow => synthesize_bark(p, 0.6),
        SoundCue::Purr => synthesize_pant_burst(p),
        SoundCue::Paw => synthesize_paw(p * 1.05),
        SoundCue::Tap => synthesize_tap(p * 0.98),
        SoundCue::Roll => synthesize_roll_burst(p * 0.96),
        SoundCue::Alert => synthesize_dog_whine(p),
        SoundCue::Wake => synthesize_dog_yawn_sigh(p * 1.15),
        SoundCue::Rub => synthesize_dog_chuff(p),
        SoundCue::Drop => synthesize_drop(p * 0.95),
        SoundCue::Sleep => synthesize_dog_yawn_sigh(p),
    }
}

/// Lightweight deterministic white-noise sample in `[-1.0, 1.0]` for soft dog pant/chuff synthesis.
#[inline]
fn soft_noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    ((*seed >> 9) as f32 / (1u32 << 23) as f32) * 2.0 - 1.0
}

/// Cheerful short Mameshiba bark / "woof!" (playful single or light double yip when loud).
fn synthesize_bark(pitch_mult: f32, loud: f32) -> Vec<f32> {
    let l = loud.clamp(0.0, 1.0);
    let dur = if l > 0.72 { 0.34 } else { 0.19 };
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    let mut rng = 0xB412_CAFE_u32;
    let mut lp = 0.0_f32;

    let render_woof = |u: f32, phase: &mut f32, rng: &mut u32, lp: &mut f32, gain: f32| -> f32 {
        // Snappy rounded attack, bouncy mid decay: "wuh-oof!"
        let env = (u / 0.10).min(1.0).powf(0.8) * (1.0 - u).powf(1.55);
        // Classic short Shiba bark pitch arc: quick lift up then cheerful drop
        let freq = (320.0 + 175.0 * (1.0 - u).powf(1.4) + 55.0 * (PI * u * 1.4).sin()) * pitch_mult;
        *phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        let voice = 0.56 * phase.sin() + 0.30 * (2.0 * *phase).sin() + 0.14 * (3.0 * *phase).sin();
        // Gentle low-pass breathy onset simulating the soft "w-" consonant
        let raw_n = soft_noise(rng);
        *lp += 0.14 * (raw_n - *lp);
        let breath = *lp * (1.0 - (u / 0.45).min(1.0)) * 0.48;
        (voice + breath) * env * gain
    };

    for i in 0..total {
        let u = i as f32 / total as f32;
        let sample = if l > 0.72 {
            if u < 0.44 {
                render_woof(u / 0.44, &mut phase, &mut rng, &mut lp, 0.36 + 0.10 * l)
            } else if u > 0.54 {
                render_woof(
                    (u - 0.54) / 0.46,
                    &mut phase,
                    &mut rng,
                    &mut lp,
                    0.30 + 0.08 * l,
                )
            } else {
                0.0
            }
        } else {
            render_woof(u, &mut phase, &mut rng, &mut lp, 0.38 + 0.10 * l)
        };
        out.push(sample);
    }
    out
}

/// Happy soft Shiba pant/chuff burst (replaces cat purr cue).
fn synthesize_pant_burst(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.42_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0xD06A_1234_u32;
    let mut lp = 0.0_f32;
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let u = i as f32 / total as f32;
        let env = (u / 0.12).min(1.0) * ((1.0 - u) / 0.22).min(1.0);
        // Two gentle playful "heh-heh" breaths
        let pulse = (0.5 - 0.5 * (2.0 * PI * 4.8 * pitch_mult * t).cos()).powf(1.6);
        let n = soft_noise(&mut rng);
        lp += 0.085 * (n - lp);
        let warm_hum = 0.22 * (2.0 * PI * 195.0 * pitch_mult * t).sin();
        out.push((lp * 1.45 + warm_hum) * pulse * env * 0.28);
    }
    out
}

/// Seamless 1.0 s happy rhythmic Shiba pant loop (replaces cat purr loop).
fn synthesize_pant_loop(pitch_mult: f32) -> Vec<f32> {
    let total = SAMPLE_RATE as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0xF10F_5678_u32;
    let mut lp = 0.0_f32;
    let rate_hz = (4.0 * pitch_mult).round().max(3.0);
    let hum_hz = (180.0 * pitch_mult).round().max(130.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let puff = (0.5 - 0.5 * (2.0 * PI * rate_hz * t).cos()).powf(1.8);
        let n = soft_noise(&mut rng);
        lp += 0.075 * (n - lp);
        let hum = 0.18 * (2.0 * PI * hum_hz * t).sin();
        out.push((lp * 1.2 + hum) * puff * 0.22);
    }
    out
}

/// Cozy 2.0 s sleepy dog breath loop.
fn synthesize_dog_sleep_loop(pitch_mult: f32) -> Vec<f32> {
    let total = (SAMPLE_RATE * 2) as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0x51EE_9999_u32;
    let mut lp = 0.0_f32;
    let base_hz = (68.0 * pitch_mult).round().max(48.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let breath = (0.5 - 0.5 * (2.0 * PI * 0.5 * t).cos()).powf(1.6);
        let n = soft_noise(&mut rng);
        lp += 0.045 * (n - lp);
        let sigh = 0.25 * (2.0 * PI * base_hz * t).sin();
        out.push((lp * 0.85 + sigh) * breath * 0.20);
    }
    out
}

/// Gentle high-to-low Shiba attention whine.
fn synthesize_dog_whine(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.26_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.18).min(1.0) * (1.0 - u).powf(1.35);
        let freq = (540.0 + 180.0 * (PI * u).sin() - 120.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push((0.78 * phase.sin() + 0.22 * (2.0 * phase).sin()) * env * 0.24);
    }
    out
}

/// Playful soft chuff when picked up or petted.
fn synthesize_dog_chuff(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.14_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0xC4FF_4321_u32;
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.12).min(1.0) * (1.0 - u).powf(1.8);
        let n = soft_noise(&mut rng);
        lp += 0.11 * (n - lp);
        phase += 2.0 * PI * (240.0 - 90.0 * u) * pitch_mult / SAMPLE_RATE as f32;
        out.push((lp * 1.1 + 0.32 * phase.sin()) * env * 0.28);
    }
    out
}

/// Soft sleepy sigh / mini-yawn cue.
fn synthesize_dog_yawn_sigh(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.30_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0x7A44_0001_u32;
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.24).min(1.0) * (1.0 - u).powf(1.45);
        let n = soft_noise(&mut rng);
        lp += 0.055 * (n - lp);
        let freq = (420.0 - 210.0 * u * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push((0.55 * phase.sin() + lp * 0.65) * env * 0.22);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeBackend {
        plays: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
        loop_active: bool,
        play_until: Option<Instant>,
    }

    impl AudioBackend for FakeBackend {
        fn play(&mut self, _payload: AudioPayload, _volume: f32, _pitch_mult: f32) {
            self.plays.fetch_add(1, Ordering::SeqCst);
            self.play_until = Some(Instant::now() + Duration::from_millis(20));
        }

        fn sync_loops(
            &mut self,
            purr: bool,
            roll: bool,
            sleep: bool,
            _is_dog: bool,
            _volume: f32,
            _pitch_mult: f32,
        ) {
            self.loop_active = purr || roll || sleep;
        }

        fn step_loops(&mut self, _dt_secs: f32) {}

        fn is_playing(&mut self) -> bool {
            self.loop_active || self.play_until.is_some_and(|t| Instant::now() < t)
        }

        fn stop_all(&mut self) {
            self.loop_active = false;
            self.play_until = None;
        }
    }

    impl Drop for FakeBackend {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn audio_controller_opens_on_demand_and_auto_releases_stream_after_idle_timeout() {
        let opens = Arc::new(AtomicUsize::new(0));
        let plays = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));

        let opens_f = Arc::clone(&opens);
        let plays_f = Arc::clone(&plays);
        let drops_f = Arc::clone(&drops);

        let mut controller = AudioController::with_backend_factory(
            true,
            0.8,
            Duration::from_millis(60),
            Arc::new(move || {
                opens_f.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(FakeBackend {
                    plays: Arc::clone(&plays_f),
                    drops: Arc::clone(&drops_f),
                    loop_active: false,
                    play_until: None,
                }))
            }),
        );

        assert_eq!(opens.load(Ordering::SeqCst), 0);
        // Inactive loop sync must not open a stream either.
        controller.sync_loops(false, false, false, None);
        assert_eq!(opens.load(Ordering::SeqCst), 0);

        assert!(controller.play_for_action(PetAction::Meow, None));

        let deadline = Instant::now() + Duration::from_secs(2);
        while drops.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(15));
        }

        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert_eq!(plays.load(Ordering::SeqCst), 1);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "idle audio stream must auto-release when playback finishes"
        );
    }

    #[test]
    fn continuous_loops_keep_stream_alive_until_stopped_then_auto_release() {
        let opens = Arc::new(AtomicUsize::new(0));
        let plays = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));

        let opens_f = Arc::clone(&opens);
        let plays_f = Arc::clone(&plays);
        let drops_f = Arc::clone(&drops);

        let mut controller = AudioController::with_backend_factory(
            true,
            0.8,
            Duration::from_millis(60),
            Arc::new(move || {
                opens_f.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(FakeBackend {
                    plays: Arc::clone(&plays_f),
                    drops: Arc::clone(&drops_f),
                    loop_active: false,
                    play_until: None,
                }))
            }),
        );

        controller.sync_loops(true, false, false, None);
        thread::sleep(Duration::from_millis(110));
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            0,
            "active purr loop must keep stream alive"
        );

        controller.sync_loops(false, false, false, None);
        let deadline = Instant::now() + Duration::from_secs(2);
        while drops.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "stream must auto-release after continuous loops stop"
        );
    }

    #[test]
    fn coat_pitch_multipliers_match_demo_specification() {
        assert!((coat_pitch_multiplier(BUILTIN_BLACK_CAT_ID) - 1.06).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_ORANGE_CAT_ID) - 0.88).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_TUXEDO_CAT_ID) - 1.02).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_CALICO_CAT_ID) - 0.96).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_PIDAN_ID) - 1.04).abs() < 1e-4);
        assert!(is_shiba_pack(BUILTIN_PIDAN_ID));
        assert!(!is_shiba_pack(BUILTIN_BLACK_CAT_ID));
        let bark = synthesize_dog_cue_pitched(SoundCue::Meow, 1.04);
        assert!(bark.len() > 4000);
        assert!(bark.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        let pant = synthesize_dog_cue_pitched(SoundCue::Purr, 1.04);
        assert!(pant.len() > 4000);
        assert!(pant.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!((coat_pitch_multiplier("custom-pack") - 1.0).abs() < 1e-4);
    }

    #[test]
    fn muted_controller_never_opens_audio_stream() {
        let opens = Arc::new(AtomicUsize::new(0));
        let opens_f = Arc::clone(&opens);
        let mut controller = AudioController::with_backend_factory(
            false,
            0.8,
            Duration::from_millis(50),
            Arc::new(move || {
                opens_f.fetch_add(1, Ordering::SeqCst);
                Err("should not open".to_string())
            }),
        );
        assert!(!controller.play_for_action(PetAction::Meow, None));
        assert!(!controller.play_meow(1.0, None));
        controller.sync_loops(true, true, true, None);
        assert_eq!(opens.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn procedural_sound_synthesizer_produces_bounded_nonzero_pcm() {
        for cue in [
            SoundCue::Meow,
            SoundCue::Purr,
            SoundCue::Paw,
            SoundCue::Tap,
            SoundCue::Roll,
            SoundCue::Alert,
            SoundCue::Wake,
            SoundCue::Rub,
            SoundCue::Drop,
            SoundCue::Sleep,
        ] {
            let pcm = synthesize_cue(cue);
            assert!(pcm.len() > 1000, "cue {cue:?} too short");
            let peak = pcm.iter().fold(0.0_f32, |acc, &v| acc.max(v.abs()));
            assert!(peak > 0.05 && peak <= 1.0, "cue {cue:?} peak={peak}");
        }
    }
}

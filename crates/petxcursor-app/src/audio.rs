#![cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]

use petxcursor_core::state_machine::PetAction;
use petxcursor_pack::{
    LoadedPetPack, RigPreset, RigVoice, BUILTIN_BLACK_CAT_ID, BUILTIN_CALICO_CAT_ID,
    BUILTIN_GOLDEN_HAMSTER_ID, BUILTIN_MINT_SLIME_ID, BUILTIN_ORANGE_CAT_ID,
    BUILTIN_SCARF_PENGUIN_ID, BUILTIN_SHIBA_BLACK_ID, BUILTIN_SHIBA_YELLOW_ID,
    BUILTIN_SNOW_GHOST_ID, BUILTIN_TUXEDO_CAT_ID,
};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use rodio::buffer::SamplesBuffer;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use rodio::source::Source;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use rodio::{Decoder, OutputStream, Sink};
use std::collections::HashMap;
use std::f32::consts::PI;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, warn};

const SAMPLE_RATE: u32 = 44_100;
const DEFAULT_IDLE_RELEASE_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(any(target_os = "macos", target_os = "windows"))]
const SLEEP_LOOP_MAX_DURATION: Duration = Duration::from_secs(14);
const WORKER_POLL_INTERVAL: Duration = Duration::from_millis(25);
const WAV_CACHE_LIMIT: usize = 16;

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
        BUILTIN_SHIBA_YELLOW_ID => 0.90,
        BUILTIN_SHIBA_BLACK_ID => 0.98,
        _ => 1.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VoiceSpecies {
    #[default]
    Cat,
    Dog,
    Squeak,
}

#[inline]
pub fn voice_species_for_pack_id(pack_id: &str) -> VoiceSpecies {
    match pack_id {
        BUILTIN_SHIBA_YELLOW_ID | BUILTIN_SHIBA_BLACK_ID => VoiceSpecies::Dog,
        BUILTIN_GOLDEN_HAMSTER_ID
        | BUILTIN_SCARF_PENGUIN_ID
        | BUILTIN_SNOW_GHOST_ID
        | BUILTIN_MINT_SLIME_ID => VoiceSpecies::Squeak,
        _ => VoiceSpecies::Cat,
    }
}

#[inline]
fn voice_species_for_pack(pack: Option<&LoadedPetPack>) -> VoiceSpecies {
    let Some(pack) = pack else {
        return VoiceSpecies::Cat;
    };
    if let Some(rig) = pack.manifest.rig.as_ref() {
        let voice = rig.voice.unwrap_or(match rig.preset {
            RigPreset::Cat => RigVoice::Cat,
            RigPreset::Shiba | RigPreset::Mameshiba => RigVoice::Dog,
            RigPreset::Hamster => RigVoice::Squeak,
        });
        return match voice {
            RigVoice::Cat => VoiceSpecies::Cat,
            RigVoice::Dog => VoiceSpecies::Dog,
            RigVoice::Squeak => VoiceSpecies::Squeak,
        };
    }
    voice_species_for_pack_id(pack.id())
}

#[derive(Debug, Clone)]
pub enum AudioPayload {
    WavBytes(Arc<[u8]>),
    SynthPcm(Arc<[f32]>),
}

type LoopAudioBytes = (Option<Arc<[u8]>>, Option<Arc<[u8]>>, Option<Arc<[u8]>>);
type LoopAudioPaths = (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>);

enum AudioCommand {
    PlayCue {
        cue: SoundCue,
        loud: Option<f32>,
        species: VoiceSpecies,
        wav_path: Option<PathBuf>,
        volume: f32,
        pitch_mult: f32,
    },
    SyncLoops {
        purr: bool,
        roll: bool,
        sleep: bool,
        volume: f32,
        pitch_mult: f32,
        species: VoiceSpecies,
        loop_paths: LoopAudioPaths,
    },
    StopAll,
    Shutdown,
}

trait AudioBackend {
    fn play(&mut self, payload: AudioPayload, volume: f32, pitch_mult: f32);
    #[allow(clippy::too_many_arguments)]
    fn sync_loops(
        &mut self,
        purr: bool,
        roll: bool,
        sleep: bool,
        volume: f32,
        pitch_mult: f32,
        species: VoiceSpecies,
        custom_loops: LoopAudioBytes,
        loop_paths: &LoopAudioPaths,
    );
    fn step_loops(&mut self, dt_secs: f32);
    fn is_playing(&mut self) -> bool;
    fn stop_all(&mut self);
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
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

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct RodioBackend {
    _stream: OutputStream,
    handle: rodio::OutputStreamHandle,
    active_sinks: Vec<Sink>,
    purr_loop: Option<LoopSlot>,
    roll_loop: Option<LoopSlot>,
    sleep_loop: Option<LoopSlot>,
    loop_pitch: f32,
    loop_species: VoiceSpecies,
    loop_paths: LoopAudioPaths,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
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
            loop_species: VoiceSpecies::Cat,
            loop_paths: (None, None, None),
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
        custom_bytes: Option<Arc<[u8]>>,
        make_pcm: fn(f32) -> Vec<f32>,
    ) {
        if want_active {
            if let Some(existing) = slot.as_mut() {
                existing.active = true;
                existing.target_volume = volume;
            } else if let Ok(sink) = Sink::try_new(handle) {
                sink.set_volume(0.001);
                let mut loaded_custom = false;
                if let Some(bytes) = custom_bytes {
                    let cursor = Cursor::new(bytes.to_vec());
                    match Decoder::new(cursor) {
                        Ok(source) => {
                            let speed = pitch_mult.clamp(0.5, 2.0);
                            if (speed - 1.0).abs() > 0.005 {
                                sink.append(source.speed(speed).repeat_infinite());
                            } else {
                                sink.append(source.repeat_infinite());
                            }
                            loaded_custom = true;
                        }
                        Err(err) => {
                            warn!(error = %err, "failed to decode pack loop audio; falling back to synthesized loop");
                        }
                    }
                }
                if !loaded_custom {
                    let pcm = make_pcm(pitch_mult);
                    let src = SamplesBuffer::new(1, SAMPLE_RATE, pcm).repeat_infinite();
                    sink.append(src);
                }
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

#[cfg(any(target_os = "macos", target_os = "windows"))]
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
        volume: f32,
        pitch_mult: f32,
        species: VoiceSpecies,
        custom_loops: LoopAudioBytes,
        loop_paths: &LoopAudioPaths,
    ) {
        if (pitch_mult - self.loop_pitch).abs() > 0.03
            || species != self.loop_species
            || *loop_paths != self.loop_paths
        {
            // Coat, species, or custom pack audio changed while loops were running: restart with the new voice.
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
            self.loop_species = species;
            self.loop_paths = loop_paths.clone();
        }
        let purr_fn: fn(f32) -> Vec<f32> = match species {
            VoiceSpecies::Cat => synthesize_purr_loop,
            VoiceSpecies::Dog => synthesize_dog_pant_loop,
            VoiceSpecies::Squeak => synthesize_squeak_purr_loop,
        };
        let roll_fn: fn(f32) -> Vec<f32> = match species {
            VoiceSpecies::Cat => synthesize_roll_loop,
            VoiceSpecies::Dog => synthesize_dog_roll_loop,
            VoiceSpecies::Squeak => synthesize_squeak_roll_loop,
        };
        let sleep_fn: fn(f32) -> Vec<f32> = match species {
            VoiceSpecies::Cat => synthesize_sleep_loop,
            VoiceSpecies::Dog => synthesize_dog_sleep_loop,
            VoiceSpecies::Squeak => synthesize_squeak_sleep_loop,
        };
        Self::sync_single_loop(
            &self.handle,
            &mut self.purr_loop,
            purr,
            volume * 0.65,
            pitch_mult,
            0.35,
            0.60,
            None,
            custom_loops.0,
            purr_fn,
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
            custom_loops.1,
            roll_fn,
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
            custom_loops.2,
            sleep_fn,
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
    loops_active: (bool, bool, bool),
    loops_paths: LoopAudioPaths,
}

impl AudioController {
    pub fn new(enabled: bool, volume: f32) -> Self {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let factory: BackendFactory =
            Arc::new(|| RodioBackend::open().map(|b| Box::new(b) as Box<dyn AudioBackend>));
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let factory: BackendFactory =
            Arc::new(|| Err("audio output is unsupported on this host".to_string()));
        Self::with_backend_factory(enabled, volume, DEFAULT_IDLE_RELEASE_TIMEOUT, factory)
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
            loops_active: (false, false, false),
            loops_paths: (None, None, None),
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
            self.loops_active = (false, false, false);
            self.loops_paths = (None, None, None);
            if let Some(worker) = self.worker.as_ref() {
                let _ = worker.tx.send(AudioCommand::StopAll);
            }
        }
    }

    pub fn play_for_action(&mut self, action: PetAction, pack: Option<&LoadedPetPack>) -> bool {
        let Some(cue) = SoundCue::from_action(action) else {
            return false;
        };
        self.play_cue(cue, Some(action), pack, false)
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

        let species = voice_species_for_pack(pack);
        let coat_pitch = pack.map_or(1.0, |p| coat_pitch_multiplier(p.id()));
        let pitch_mult = coat_pitch * self.next_jitter(0.08);
        let vol = (self.volume * (0.78 + 0.22 * loud.clamp(0.0, 1.0))).clamp(0.0, 1.0);
        self.dispatch_command(AudioCommand::PlayCue {
            cue: SoundCue::Meow,
            loud: Some(loud),
            species,
            wav_path: resolve_pack_sound_path(pack, Some(PetAction::Meow), "meow"),
            volume: vol,
            pitch_mult,
        })
    }

    pub fn play_named_cue(&mut self, cue: SoundCue, pack: Option<&LoadedPetPack>) -> bool {
        self.play_cue(cue, None, pack, false)
    }

    pub fn audition_action(&mut self, action: PetAction, pack: Option<&LoadedPetPack>) -> bool {
        let cue = SoundCue::from_audition_action(action);
        self.play_cue(cue, Some(action), pack, true)
    }

    /// Synchronize continuous audio loops (`purr`, `roll`, `sleep`), preferring custom pack files
    /// when available and falling back to synthesized loops. Never opens a stream when idle.
    pub fn sync_loops(
        &mut self,
        purr: bool,
        roll: bool,
        sleep: bool,
        pack: Option<&LoadedPetPack>,
    ) {
        let want = if self.enabled && self.volume > 0.001 {
            (purr, roll, sleep)
        } else {
            (false, false, false)
        };
        let loop_paths = (
            resolve_pack_sound_path(pack, Some(PetAction::Purr), "purr"),
            resolve_pack_sound_path(pack, Some(PetAction::Roll), "roll"),
            resolve_pack_sound_path(pack, Some(PetAction::Sleep), "sleep"),
        );
        if want == self.loops_active && loop_paths == self.loops_paths {
            return;
        }
        let was_any = self.loops_active.0 || self.loops_active.1 || self.loops_active.2;
        self.loops_active = want;
        self.loops_paths = loop_paths.clone();
        let want_any = want.0 || want.1 || want.2;
        if !want_any && !was_any {
            return;
        }
        if !want_any && self.worker.is_none() {
            return;
        }

        let coat_pitch = pack.map_or(1.0, |p| coat_pitch_multiplier(p.id()));
        let species = voice_species_for_pack(pack);
        self.dispatch_command(AudioCommand::SyncLoops {
            purr: want.0,
            roll: want.1,
            sleep: want.2,
            volume: self.volume,
            pitch_mult: coat_pitch,
            species,
            loop_paths,
        });
    }

    fn play_cue(
        &mut self,
        cue: SoundCue,
        action: Option<PetAction>,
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

        let species = voice_species_for_pack(pack);
        let coat_pitch = pack.map_or(1.0, |p| coat_pitch_multiplier(p.id()));
        let pitch_mult = coat_pitch * self.next_jitter(0.06);
        self.dispatch_command(AudioCommand::PlayCue {
            cue,
            loud: None,
            species,
            wav_path: resolve_pack_sound_path(pack, action, cue.pack_key()),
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
        self.loops_active = (false, false, false);
        self.loops_paths = (None, None, None);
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

fn resolve_pack_sound_path(
    pack: Option<&LoadedPetPack>,
    action: Option<PetAction>,
    fallback_key: &str,
) -> Option<PathBuf> {
    let pack = pack?;
    let root = pack.source_path.as_ref()?;
    if !root.is_dir() {
        return None;
    }
    if let Some(act) = action {
        if let Some(sound_key) = pack.clips.get(&act).and_then(|c| c.sound.as_deref()) {
            if let Some(rel) = pack.manifest.sounds.get(sound_key) {
                return Some(root.join(rel));
            }
        }
    }
    let rel = pack.manifest.sounds.get(fallback_key)?;
    Some(root.join(rel))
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
    let mut wav_cache: HashMap<PathBuf, Option<Arc<[u8]>>> = HashMap::new();

    loop {
        let poll = WORKER_POLL_INTERVAL.min(idle_timeout / 4 + Duration::from_millis(5));
        let cmd = rx.recv_timeout(poll);
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32().min(0.1);
        last_tick = now;

        match cmd {
            Ok(AudioCommand::PlayCue {
                cue,
                loud,
                species,
                wav_path,
                volume,
                pitch_mult,
            }) => {
                let payload = resolve_worker_payload(
                    cue,
                    loud,
                    species,
                    wav_path.as_deref(),
                    pitch_mult,
                    &mut wav_cache,
                );
                backend.play(payload, volume, pitch_mult);
                idle_since = None;
            }
            Ok(AudioCommand::SyncLoops {
                purr,
                roll,
                sleep,
                volume,
                pitch_mult,
                species,
                loop_paths,
            }) => {
                let custom_loops = (
                    if purr {
                        loop_paths
                            .0
                            .as_deref()
                            .and_then(|p| load_wav_cached(p, &mut wav_cache))
                    } else {
                        None
                    },
                    if roll {
                        loop_paths
                            .1
                            .as_deref()
                            .and_then(|p| load_wav_cached(p, &mut wav_cache))
                    } else {
                        None
                    },
                    if sleep {
                        loop_paths
                            .2
                            .as_deref()
                            .and_then(|p| load_wav_cached(p, &mut wav_cache))
                    } else {
                        None
                    },
                );
                backend.sync_loops(
                    purr,
                    roll,
                    sleep,
                    volume,
                    pitch_mult,
                    species,
                    custom_loops,
                    &loop_paths,
                );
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

fn resolve_worker_payload(
    cue: SoundCue,
    loud: Option<f32>,
    species: VoiceSpecies,
    wav_path: Option<&Path>,
    pitch_mult: f32,
    wav_cache: &mut HashMap<PathBuf, Option<Arc<[u8]>>>,
) -> AudioPayload {
    if let Some(path) = wav_path {
        if let Some(bytes) = load_wav_cached(path, wav_cache) {
            return AudioPayload::WavBytes(bytes);
        }
    }
    let pcm = match (cue, loud, species) {
        (SoundCue::Meow, Some(loud), VoiceSpecies::Cat) => synthesize_meow(pitch_mult, loud),
        (SoundCue::Meow, Some(loud), VoiceSpecies::Dog) => synthesize_bark(pitch_mult, loud),
        (SoundCue::Meow, Some(loud), VoiceSpecies::Squeak) => synthesize_squeak(pitch_mult, loud),
        _ => synthesize_cue_for_species(cue, pitch_mult, species),
    };
    AudioPayload::SynthPcm(Arc::from(pcm))
}

fn load_wav_cached(
    path: &Path,
    cache: &mut HashMap<PathBuf, Option<Arc<[u8]>>>,
) -> Option<Arc<[u8]>> {
    if let Some(cached) = cache.get(path) {
        return cached.clone();
    }
    if cache.len() >= WAV_CACHE_LIMIT {
        cache.clear();
    }
    let bytes = std::fs::read(path)
        .ok()
        .filter(|bytes| !bytes.is_empty())
        .map(Arc::<[u8]>::from);
    cache.insert(path.to_path_buf(), bytes.clone());
    bytes
}

/// Deterministic, pleasant procedural pet sound synthesizer (44.1 kHz mono f32)
/// with species-distinct voices (Cat, Shiba Dog, and Hamster Squeak) and coat-pitch scaling.
pub fn synthesize_cue_for_species(
    cue: SoundCue,
    pitch_mult: f32,
    species: VoiceSpecies,
) -> Vec<f32> {
    let p = pitch_mult.clamp(0.65, 1.5);
    match (species, cue) {
        (VoiceSpecies::Cat, SoundCue::Meow) => synthesize_meow(p, 0.5),
        (VoiceSpecies::Cat, SoundCue::Purr) => synthesize_purr_burst(p),
        (VoiceSpecies::Cat, SoundCue::Paw) => synthesize_paw(p),
        (VoiceSpecies::Cat, SoundCue::Tap) => synthesize_tap(p),
        (VoiceSpecies::Cat, SoundCue::Roll) => synthesize_roll_burst(p),
        (VoiceSpecies::Cat, SoundCue::Alert) => synthesize_alert(p),
        (VoiceSpecies::Cat, SoundCue::Wake) => synthesize_wake(p),
        (VoiceSpecies::Cat, SoundCue::Rub) => synthesize_rub(p),
        (VoiceSpecies::Cat, SoundCue::Drop) => synthesize_drop(p),
        (VoiceSpecies::Cat, SoundCue::Sleep) => synthesize_sleep_sigh(p),
        (VoiceSpecies::Dog, SoundCue::Meow) => synthesize_bark(p, 0.76),
        (VoiceSpecies::Dog, SoundCue::Purr) => synthesize_dog_pant_burst(p),
        (VoiceSpecies::Dog, SoundCue::Paw) => synthesize_dog_paw(p),
        (VoiceSpecies::Dog, SoundCue::Tap) => synthesize_dog_tap(p),
        (VoiceSpecies::Dog, SoundCue::Roll) => synthesize_dog_roll_burst(p),
        (VoiceSpecies::Dog, SoundCue::Alert) => synthesize_dog_alert(p),
        (VoiceSpecies::Dog, SoundCue::Wake) => synthesize_dog_wake(p),
        (VoiceSpecies::Dog, SoundCue::Rub) => synthesize_dog_rub(p),
        (VoiceSpecies::Dog, SoundCue::Drop) => synthesize_dog_drop(p),
        (VoiceSpecies::Dog, SoundCue::Sleep) => synthesize_dog_sleep_sigh(p),
        (VoiceSpecies::Squeak, SoundCue::Meow) => synthesize_squeak(p, 0.65),
        (VoiceSpecies::Squeak, SoundCue::Purr) => synthesize_squeak_purr_burst(p),
        (VoiceSpecies::Squeak, SoundCue::Paw) => synthesize_squeak_paw(p),
        (VoiceSpecies::Squeak, SoundCue::Tap) => synthesize_squeak_tap(p),
        (VoiceSpecies::Squeak, SoundCue::Roll) => synthesize_squeak_roll_burst(p),
        (VoiceSpecies::Squeak, SoundCue::Alert) => synthesize_squeak_alert(p),
        (VoiceSpecies::Squeak, SoundCue::Wake) => synthesize_squeak_wake(p),
        (VoiceSpecies::Squeak, SoundCue::Rub) => synthesize_squeak_rub(p),
        (VoiceSpecies::Squeak, SoundCue::Drop) => synthesize_squeak_drop(p),
        (VoiceSpecies::Squeak, SoundCue::Sleep) => synthesize_squeak_sleep_sigh(p),
    }
}

#[cfg(test)]
pub fn synthesize_cue(cue: SoundCue) -> Vec<f32> {
    synthesize_cue_for_species(cue, 1.0, VoiceSpecies::Cat)
}

/// Second-order constant-0dB-peak bandpass resonator modeling animal vocal-tract formants.
struct BiquadBp {
    b0: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl BiquadBp {
    fn new(freq_hz: f32, q: f32) -> Self {
        let mut s = Self {
            b0: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        };
        s.set_params(freq_hz, q);
        s
    }

    fn set_params(&mut self, freq_hz: f32, q: f32) {
        let f = freq_hz.clamp(40.0, SAMPLE_RATE as f32 * 0.44);
        let w0 = 2.0 * PI * (f / SAMPLE_RATE as f32);
        let alpha = w0.sin() / (2.0 * q.max(0.35));
        let inv_a0 = 1.0 / (1.0 + alpha);
        self.b0 = alpha * inv_a0;
        self.b2 = -alpha * inv_a0;
        self.a1 = (-2.0 * w0.cos()) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Deterministic white noise sample in `-1.0..=1.0`.
#[inline]
fn next_white(rng: &mut u32) -> f32 {
    *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    ((*rng >> 9) as f32) / ((1u32 << 23) as f32) * 2.0 - 1.0
}

/// Soft low-pass breath noise helper for organic dog panting, sighing, and chesty barks.
#[inline]
fn next_breath_sample(rng: &mut u32, lp_state: &mut f32, alpha: f32) -> f32 {
    let white = next_white(rng);
    *lp_state += alpha * (white - *lp_state);
    *lp_state
}

/// Renders one formant-filtered Shiba bark syllable ("wuh" / "woof") with glottal
/// sawtooth excitation, subtle vocal-fry rasp, moving mouth formants (F1/F2/F3),
/// and a crisp snout consonant burst.
fn render_bark_syllable(out: &mut Vec<f32>, dur_s: f32, base_f0: f32, gain: f32, rng: &mut u32) {
    let len = (SAMPLE_RATE as f32 * dur_s).max(16.0) as usize;
    let mut phase = 0.0_f32;
    let mut sub_phase = 0.0_f32;
    let mut f1 = BiquadBp::new(340.0, 2.8);
    let mut f2 = BiquadBp::new(720.0, 3.6);
    let mut f3 = BiquadBp::new(2200.0, 4.5);
    let mut breath_bp = BiquadBp::new(1250.0, 1.5);
    let mut jitter_lp = 0.0_f32;

    for i in 0..len {
        let u = i as f32 / len as f32;

        // Sharp snappy bark pitch arc: quick "w" rise -> punchy "arf/oo" peak -> steep chest drop.
        let pitch_curve = if u < 0.22 {
            0.78 + 0.72 * (u / 0.22).powf(0.65)
        } else if u < 0.45 {
            1.50 - 0.16 * ((u - 0.22) / 0.23)
        } else {
            1.34 - 0.72 * ((u - 0.45) / 0.55).powf(0.75)
        };
        // Vocal roughness / subtle hoarse jitter (key difference from a clean synth sine).
        let jit = next_breath_sample(rng, &mut jitter_lp, 0.08) * 0.095;
        let f0 = base_f0 * (pitch_curve + jit).max(0.45);
        phase = (phase + f0 / SAMPLE_RATE as f32).fract();
        sub_phase = (sub_phase + (f0 * 0.5) / SAMPLE_RATE as f32).fract();

        // Asymmetric glottal pulse + mild sub-harmonic growl/rasp.
        let saw = 2.0 * phase - 1.0;
        let sub = 2.0 * sub_phase - 1.0;
        let rasp = (0.35 + 0.55 * (1.0 - (u - 0.18).abs() * 2.4).clamp(0.0, 1.0)) * 0.34;
        let noise = next_white(rng);
        let glottal = (saw * 0.78 + sub * rasp + noise * 0.26).tanh();

        // Move vowel formants smoothly across "w" -> "aw/oo" -> closed snout release.
        let open = if u < 0.28 {
            (u / 0.28).powf(0.7)
        } else {
            (1.0 - ((u - 0.28) / 0.72)).powf(0.85)
        };
        if i % 8 == 0 {
            f1.set_params(330.0 + 360.0 * open, 2.7);
            f2.set_params(680.0 + 720.0 * open, 3.6);
            f3.set_params(2050.0 + 750.0 * open, 4.4);
            breath_bp.set_params(1100.0 + 680.0 * u, 1.4);
        }

        let vocal =
            f1.process(glottal) * 1.45 + f2.process(glottal) * 1.10 + f3.process(glottal) * 0.45;
        let breath_env = ((1.0 - (u / 0.22)).clamp(0.0, 1.0) * 0.55)
            + (((u - 0.58) / 0.42).clamp(0.0, 1.0) * 0.40);
        let snout = breath_bp.process(noise) * breath_env * 0.42;

        // Crisp plosive attack + tight cutoff so it feels barked, never dragged out.
        let env = (u / 0.055).min(1.0) * (1.0 - u).powf(1.35);
        let sample = ((vocal * 0.92 + snout) * env * gain * 1.55).tanh();
        out.push((sample * 0.88).clamp(-0.96, 0.96));
    }
}

/// Formant-synthesized Shiba Inu bark: bouncy double "wuh-woof!" when expressive/auditioned,
/// or a quick crisp "woof!" when quiet.
fn synthesize_bark(pitch_mult: f32, loud: f32) -> Vec<f32> {
    let l = loud.clamp(0.0, 1.0);
    let mut rng = 0xB412_CAFE_u32;
    let f0 = 248.0 * pitch_mult.clamp(0.7, 1.4);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.42) as usize);

    if l > 0.60 {
        // Classic bright Shiba double bark: short "wuh" + crisp gap + fuller "woof!".
        render_bark_syllable(&mut out, 0.115, f0 * 0.96, 0.72 + 0.18 * l, &mut rng);
        out.resize(out.len() + (SAMPLE_RATE as f32 * 0.068) as usize, 0.0);
        render_bark_syllable(&mut out, 0.145, f0 * 1.08, 0.86 + 0.14 * l, &mut rng);
    } else {
        render_bark_syllable(&mut out, 0.135 + 0.03 * l, f0, 0.78 + 0.20 * l, &mut rng);
    }
    out
}

/// Renders one upbeat resonant dog pant cycle (alternating brighter inhale & warmer exhale).
fn render_pant_breath(
    out: &mut Vec<f32>,
    dur_s: f32,
    center_hz: f32,
    gain: f32,
    rng: &mut u32,
    add_chuff: bool,
) {
    let len = (SAMPLE_RATE as f32 * dur_s).max(16.0) as usize;
    let mut bp1 = BiquadBp::new(center_hz, 1.9);
    let mut bp2 = BiquadBp::new(center_hz * 1.95, 2.6);
    let mut phase = 0.0_f32;
    for i in 0..len {
        let u = i as f32 / len as f32;
        let env = (u / 0.18).min(1.0) * (1.0 - u).powf(1.35);
        let n = next_white(rng);
        let air = bp1.process(n) * 1.35 + bp2.process(n) * 0.65;
        let mut s = air * 0.85;
        if add_chuff {
            let f = 195.0 * (1.12 - 0.26 * u);
            phase = (phase + f / SAMPLE_RATE as f32).fract();
            s += (2.0 * phase - 1.0) * 0.10 * (1.0 - u);
        }
        out.push((s * env * gain * 1.45).tanh().clamp(-0.92, 0.92));
    }
}

/// Cheerful brisk Shiba panting burst ("huh-heh-huh-heh") for affection cues & audition.
fn synthesize_dog_pant_burst(pitch_mult: f32) -> Vec<f32> {
    let mut rng = 0xD06A_1234_u32;
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.72) as usize);
    let p = pitch_mult.clamp(0.7, 1.35);
    for idx in 0..4 {
        let exhale = idx % 2 == 0;
        let freq = if exhale { 920.0 * p } else { 1180.0 * p };
        render_pant_breath(
            &mut out,
            if exhale { 0.115 } else { 0.095 },
            freq,
            if exhale { 0.72 } else { 0.56 },
            &mut rng,
            exhale,
        );
        out.resize(out.len() + (SAMPLE_RATE as f32 * 0.038) as usize, 0.0);
    }
    out
}

/// Seamless 1.0 s happy Shiba panting loop (4 alternating breaths/sec).
fn synthesize_dog_pant_loop(pitch_mult: f32) -> Vec<f32> {
    let mut rng = 0xD06B_5678_u32;
    let mut out = Vec::with_capacity(SAMPLE_RATE as usize);
    let p = pitch_mult.clamp(0.7, 1.35);
    for idx in 0..4 {
        let exhale = idx % 2 == 0;
        let freq = if exhale { 900.0 * p } else { 1160.0 * p };
        render_pant_breath(
            &mut out,
            0.16,
            freq,
            if exhale { 0.56 } else { 0.44 },
            &mut rng,
            exhale,
        );
        out.resize(out.len() + (SAMPLE_RATE as f32 * 0.09) as usize, 0.0);
    }
    out.resize(SAMPLE_RATE as usize, 0.0);
    out
}

/// Warmer, slightly deeper dog paw thump compared to a nimble cat tap.
fn synthesize_dog_paw(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.105_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (1.0 - u).powf(2.0);
        let freq = (210.0 - 115.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push((0.82 * phase.sin() + 0.18 * (2.0 * phase).sin()) * env * 0.42);
    }
    out
}

fn synthesize_dog_tap(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.078_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (1.0 - u).powf(2.3);
        let freq = (360.0 - 130.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.34);
    }
    out
}

fn synthesize_dog_roll_burst(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.16_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.18).min(1.0) * (1.0 - u).powf(1.55);
        let freq = (175.0 + 190.0 * (PI * u).sin()) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push((0.78 * phase.sin() + 0.22 * (2.0 * phase).sin()) * env * 0.35);
    }
    out
}

fn synthesize_dog_roll_loop(pitch_mult: f32) -> Vec<f32> {
    let total = (SAMPLE_RATE / 2) as usize;
    let mut out = Vec::with_capacity(total);
    let base_hz = (118.0 * pitch_mult).round().max(85.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let pulse = 0.50 + 0.50 * (2.0 * PI * 4.0 * t).sin();
        let body =
            0.70 * (2.0 * PI * base_hz * t).sin() + 0.30 * (2.0 * PI * (base_hz * 1.5) * t).sin();
        out.push(body * pulse * 0.28);
    }
    out
}

/// Startled Shiba "yip-arf!" using formant-filtered glottal pulse.
fn synthesize_dog_alert(pitch_mult: f32) -> Vec<f32> {
    let mut rng = 0xA1E7_D065_u32;
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.26) as usize);
    let f0 = 330.0 * pitch_mult.clamp(0.7, 1.4);
    render_bark_syllable(&mut out, 0.095, f0 * 1.15, 0.78, &mut rng);
    out.resize(out.len() + (SAMPLE_RATE as f32 * 0.04) as usize, 0.0);
    render_bark_syllable(&mut out, 0.115, f0 * 0.92, 0.72, &mut rng);
    out
}

/// Friendly soft Shiba wake-up whine through gentle narrow formants.
fn synthesize_dog_wake(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.28_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    let mut f1 = BiquadBp::new(520.0, 4.0);
    let mut f2 = BiquadBp::new(1380.0, 5.0);
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.14).min(1.0) * (1.0 - u).powf(1.3);
        let freq = (420.0 + 190.0 * (PI * u * 0.95).sin() - 120.0 * u * u) * pitch_mult;
        phase = (phase + freq / SAMPLE_RATE as f32).fract();
        let saw = 2.0 * phase - 1.0;
        if i % 8 == 0 {
            f1.set_params(480.0 + 220.0 * (PI * u).sin(), 3.8);
            f2.set_params(1250.0 + 360.0 * (PI * u).sin(), 4.8);
        }
        let s = (f1.process(saw) * 1.1 + f2.process(saw) * 0.7) * env * 0.75;
        out.push(s.tanh().clamp(-0.92, 0.92));
    }
    out
}

fn synthesize_dog_rub(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.13_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.18).min(1.0) * (1.0 - u).powf(1.8);
        let freq = (195.0 + 115.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.32);
    }
    out
}

fn synthesize_dog_drop(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.14_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (1.0 - u).powf(2.0);
        let freq = (195.0 - 110.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        out.push(phase.sin() * env * 0.38);
    }
    out
}

/// Deep sleepy dog nasal exhale sigh (no cat purr flutter).
fn synthesize_dog_sleep_sigh(pitch_mult: f32) -> Vec<f32> {
    let dur = 0.34_f32;
    let total = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0x51EE_D065_u32;
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (u / 0.25).min(1.0) * (1.0 - u).powf(1.5);
        let freq = (145.0 - 58.0 * u) * pitch_mult;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        let breath = next_breath_sample(&mut rng, &mut lp, 0.08) * 0.72;
        out.push(((phase.sin() * 0.28 + breath) * env * 0.32).clamp(-0.9, 0.9));
    }
    out
}

/// Seamless 2.0 s gentle dog sleep breathing loop (deep slow inhale/exhale, zero cat purr flutter).
fn synthesize_dog_sleep_loop(pitch_mult: f32) -> Vec<f32> {
    let total = (SAMPLE_RATE * 2) as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0x51EE_B444_u32;
    let mut lp = 0.0_f32;
    let base_hz = (58.0 * pitch_mult).round().max(42.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let inhale = (0.5 - 0.5 * (2.0 * PI * 0.5 * t).cos()).powf(1.6);
        let breath = next_breath_sample(&mut rng, &mut lp, 0.07) * 0.65;
        let hum = (2.0 * PI * base_hz * t).sin() * 0.24;
        out.push(((hum + breath) * inhale * 0.30).clamp(-0.9, 0.9));
    }
    out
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

fn squeak_pitch(pitch_mult: f32) -> f32 {
    if pitch_mult.is_finite() {
        pitch_mult.clamp(0.72, 1.35)
    } else {
        1.0
    }
}

fn squeak_loudness(loud: f32) -> f32 {
    if loud.is_finite() {
        loud.clamp(0.0, 1.0)
    } else {
        0.5
    }
}

fn add_squeak_gap(out: &mut Vec<f32>, dur_s: f32) {
    out.resize(out.len() + (SAMPLE_RATE as f32 * dur_s) as usize, 0.0);
}

/// Soft rounded chirp syllable shared by Squeak vocalisations.
fn render_squeak_chirp(out: &mut Vec<f32>, dur_s: f32, f0: f32, f1: f32, f2: f32, gain: f32) {
    let len = (SAMPLE_RATE as f32 * dur_s.max(0.01)).max(16.0) as usize;
    let mut phase = 0.0_f32;
    for i in 0..len {
        let u = i as f32 / len as f32;
        let env = (PI * u).sin().powf(1.35);
        let freq = if u < 0.42 {
            f0 + (f1 - f0) * (u / 0.42)
        } else {
            f1 + (f2 - f1) * ((u - 0.42) / 0.58)
        };
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        let tone = 0.88 * phase.sin() + 0.12 * (2.0 * phase).sin();
        out.push((tone * env * gain).clamp(-0.92, 0.92));
    }
}

/// Soft rounded pat for light Squeak movement cues.
fn render_squeak_pat(out: &mut Vec<f32>, dur_s: f32, f_start: f32, f_end: f32, gain: f32) {
    let len = (SAMPLE_RATE as f32 * dur_s.max(0.005)).max(16.0) as usize;
    let mut phase = 0.0_f32;
    for i in 0..len {
        let u = i as f32 / len as f32;
        let env = (PI * u).sin().powf(1.6);
        let freq = f_start + (f_end - f_start) * u;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        let tone = 0.86 * phase.sin() + 0.14 * (2.0 * phase).sin();
        out.push((tone * env * gain).clamp(-0.92, 0.92));
    }
}

fn synthesize_squeak(pitch_mult: f32, loud: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let l = squeak_loudness(loud);
    let gain = 0.26 + 0.09 * l;
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.24) as usize);
    render_squeak_chirp(
        &mut out,
        0.105 + 0.025 * l,
        760.0 * p,
        1260.0 * p,
        1020.0 * p,
        gain,
    );
    if l > 0.55 {
        add_squeak_gap(&mut out, 0.032);
        render_squeak_chirp(
            &mut out,
            0.075,
            880.0 * p,
            1210.0 * p,
            980.0 * p,
            gain * 0.72,
        );
    }
    add_squeak_gap(&mut out, 0.018);
    out
}

fn synthesize_squeak_purr_burst(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.36) as usize);
    for (idx, scale) in [0.94_f32, 1.06, 0.98, 1.04].into_iter().enumerate() {
        render_squeak_chirp(
            &mut out,
            0.055,
            690.0 * scale * p,
            1010.0 * scale * p,
            870.0 * scale * p,
            0.18,
        );
        if idx < 3 {
            add_squeak_gap(&mut out, 0.042);
        }
    }
    add_squeak_gap(&mut out, 0.012);
    out
}

fn synthesize_squeak_purr_loop(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let total = SAMPLE_RATE as usize;
    let mut out = Vec::with_capacity(total);
    for idx in 0..8 {
        let scale = if idx % 2 == 0 { 0.96 } else { 1.04 };
        render_squeak_chirp(
            &mut out,
            0.075,
            660.0 * scale * p,
            940.0 * scale * p,
            820.0 * scale * p,
            0.16,
        );
        add_squeak_gap(&mut out, 0.05);
    }
    out.resize(total, 0.0);
    out
}

fn synthesize_squeak_paw(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.10) as usize);
    render_squeak_pat(&mut out, 0.030, 360.0 * p, 260.0 * p, 0.21);
    add_squeak_gap(&mut out, 0.018);
    render_squeak_pat(&mut out, 0.035, 330.0 * p, 240.0 * p, 0.19);
    add_squeak_gap(&mut out, 0.010);
    out
}

fn synthesize_squeak_tap(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.06) as usize);
    render_squeak_pat(&mut out, 0.045, 480.0 * p, 340.0 * p, 0.19);
    add_squeak_gap(&mut out, 0.008);
    out
}

fn synthesize_squeak_roll_burst(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.19) as usize);
    render_squeak_pat(&mut out, 0.045, 300.0 * p, 230.0 * p, 0.18);
    add_squeak_gap(&mut out, 0.018);
    render_squeak_pat(&mut out, 0.040, 340.0 * p, 260.0 * p, 0.18);
    add_squeak_gap(&mut out, 0.018);
    render_squeak_pat(&mut out, 0.050, 280.0 * p, 210.0 * p, 0.17);
    add_squeak_gap(&mut out, 0.008);
    out
}

fn synthesize_squeak_roll_loop(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let total = (SAMPLE_RATE / 2) as usize;
    let mut out = Vec::with_capacity(total);
    for idx in 0..4 {
        let scale = if idx % 2 == 0 { 0.96 } else { 1.05 };
        render_squeak_pat(&mut out, 0.055, 280.0 * scale * p, 205.0 * scale * p, 0.15);
        add_squeak_gap(&mut out, 0.070);
    }
    out.resize(total, 0.0);
    out
}

fn synthesize_squeak_alert(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.12) as usize);
    render_squeak_pat(&mut out, 0.035, 520.0 * p, 420.0 * p, 0.22);
    add_squeak_gap(&mut out, 0.018);
    render_squeak_pat(&mut out, 0.040, 580.0 * p, 450.0 * p, 0.19);
    add_squeak_gap(&mut out, 0.010);
    out
}

fn synthesize_squeak_wake(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.15) as usize);
    render_squeak_pat(&mut out, 0.110, 420.0 * p, 560.0 * p, 0.19);
    add_squeak_gap(&mut out, 0.015);
    out
}

fn synthesize_squeak_rub(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.10) as usize);
    render_squeak_pat(&mut out, 0.035, 310.0 * p, 220.0 * p, 0.17);
    add_squeak_gap(&mut out, 0.015);
    render_squeak_pat(&mut out, 0.035, 290.0 * p, 210.0 * p, 0.16);
    add_squeak_gap(&mut out, 0.010);
    out
}

fn synthesize_squeak_drop(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let mut out = Vec::with_capacity((SAMPLE_RATE as f32 * 0.10) as usize);
    render_squeak_pat(&mut out, 0.085, 350.0 * p, 200.0 * p, 0.21);
    add_squeak_gap(&mut out, 0.012);
    out
}

fn synthesize_squeak_sleep_sigh(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let total = (SAMPLE_RATE as f32 * 0.28) as usize;
    let mut out = Vec::with_capacity(total);
    let mut rng = 0x51EA_6501_u32;
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    for i in 0..total {
        let u = i as f32 / total as f32;
        let env = (PI * u).sin().powf(1.4);
        let freq = (210.0 - 65.0 * u) * p;
        phase += 2.0 * PI * freq / SAMPLE_RATE as f32;
        let tone = 0.82 * phase.sin() + 0.18 * (2.0 * phase).sin();
        let breath = next_breath_sample(&mut rng, &mut lp, 0.05);
        let sample = (tone * 0.78 + breath * 0.22) * env * 0.20;
        out.push(sample.clamp(-0.6, 0.6));
    }
    out
}

fn synthesize_squeak_sleep_loop(pitch_mult: f32) -> Vec<f32> {
    let p = squeak_pitch(pitch_mult);
    let total = (SAMPLE_RATE * 2) as usize;
    let mut out = Vec::with_capacity(total);
    let base_hz = (165.0 * p).round().max(110.0);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let breath = (0.5 - 0.5 * (2.0 * PI * 0.5 * t).cos()).powf(1.6);
        let flutter = 0.55 + 0.45 * (2.0 * PI * 6.0 * t).sin();
        let tone =
            0.82 * (2.0 * PI * base_hz * t).sin() + 0.18 * (2.0 * PI * base_hz * 2.0 * t).sin();
        out.push((tone * flutter * breath * 0.16).clamp(-0.5, 0.5));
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
            _volume: f32,
            _pitch_mult: f32,
            _species: VoiceSpecies,
            _custom_loops: LoopAudioBytes,
            _loop_paths: &LoopAudioPaths,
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
    fn resolve_pack_sound_path_prefers_animation_sound_binding() {
        let mut pack =
            petxcursor_pack::builtin_pack(BUILTIN_ORANGE_CAT_ID).expect("builtin orange cat");
        let dir = tempfile::tempdir().expect("tempdir");
        pack.source_path = Some(dir.path().to_path_buf());
        pack.manifest
            .sounds
            .insert("meow".to_string(), "sounds/default_meow.ogg".to_string());
        pack.manifest
            .sounds
            .insert("special_call".to_string(), "sounds/special.ogg".to_string());
        pack.clips
            .get_mut(&PetAction::Idle)
            .expect("idle clip")
            .sound = Some("special_call".to_string());

        assert_eq!(
            resolve_pack_sound_path(Some(&pack), Some(PetAction::Idle), "tap"),
            Some(dir.path().join("sounds/special.ogg"))
        );
        assert_eq!(
            resolve_pack_sound_path(Some(&pack), Some(PetAction::Meow), "meow"),
            Some(dir.path().join("sounds/default_meow.ogg"))
        );
    }

    #[test]
    fn coat_pitch_multipliers_match_demo_specification() {
        assert!((coat_pitch_multiplier(BUILTIN_BLACK_CAT_ID) - 1.06).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_ORANGE_CAT_ID) - 0.88).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_TUXEDO_CAT_ID) - 1.02).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_CALICO_CAT_ID) - 0.96).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_SHIBA_YELLOW_ID) - 0.90).abs() < 1e-4);
        assert!((coat_pitch_multiplier(BUILTIN_SHIBA_BLACK_ID) - 0.98).abs() < 1e-4);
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
        for species in [VoiceSpecies::Cat, VoiceSpecies::Dog, VoiceSpecies::Squeak] {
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
                let pcm = synthesize_cue_for_species(cue, 1.0, species);
                assert!(pcm.len() > 1000, "{species:?} cue {cue:?} too short");
                assert!(
                    pcm.iter().all(|v| v.is_finite()),
                    "{species:?} cue {cue:?} contains non-finite samples"
                );
                let peak = pcm.iter().fold(0.0_f32, |acc, &v| acc.max(v.abs()));
                assert!(
                    peak > 0.05 && peak <= 1.0,
                    "{species:?} cue {cue:?} peak={peak}"
                );
                if species == VoiceSpecies::Squeak {
                    assert!(
                        peak <= 0.5,
                        "Squeak cue {cue:?} should stay polite, peak={peak}"
                    );
                }
            }
        }
        assert_eq!(
            synthesize_cue(SoundCue::Meow),
            synthesize_cue_for_species(SoundCue::Meow, 1.0, VoiceSpecies::Cat)
        );
    }

    #[test]
    fn dog_voices_are_distinct_from_cat_voices_across_cues_and_loops() {
        assert_eq!(
            voice_species_for_pack_id(BUILTIN_BLACK_CAT_ID),
            VoiceSpecies::Cat
        );
        assert_eq!(
            voice_species_for_pack_id(BUILTIN_ORANGE_CAT_ID),
            VoiceSpecies::Cat
        );
        assert_eq!(
            voice_species_for_pack_id(BUILTIN_SHIBA_YELLOW_ID),
            VoiceSpecies::Dog
        );
        assert_eq!(
            voice_species_for_pack_id(BUILTIN_SHIBA_BLACK_ID),
            VoiceSpecies::Dog
        );
        for id in [
            BUILTIN_GOLDEN_HAMSTER_ID,
            BUILTIN_SCARF_PENGUIN_ID,
            BUILTIN_SNOW_GHOST_ID,
            BUILTIN_MINT_SLIME_ID,
        ] {
            assert_eq!(voice_species_for_pack_id(id), VoiceSpecies::Squeak);
        }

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
            let cat = synthesize_cue_for_species(cue, 1.0, VoiceSpecies::Cat);
            let dog = synthesize_cue_for_species(cue, 1.0, VoiceSpecies::Dog);
            assert_ne!(
                cat, dog,
                "expected distinct dog vs cat waveform for {cue:?}"
            );
        }

        assert_ne!(synthesize_purr_loop(1.0), synthesize_dog_pant_loop(1.0));
        assert_ne!(synthesize_roll_loop(1.0), synthesize_dog_roll_loop(1.0));
        assert_ne!(synthesize_sleep_loop(1.0), synthesize_dog_sleep_loop(1.0));
        assert_ne!(synthesize_bark(1.0, 0.3), synthesize_bark(1.0, 0.9));
    }

    fn pack_with_rig(preset: RigPreset, voice: Option<RigVoice>) -> LoadedPetPack {
        let mut pack =
            petxcursor_pack::builtin_pack_light(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        pack.manifest.rig = Some(petxcursor_pack::RigSpec {
            preset,
            voice,
            ..Default::default()
        });
        pack.manifest.sheets.clear();
        pack.manifest.animations.clear();
        pack.clips.clear();
        pack.icon = None;
        pack
    }

    #[test]
    fn squeak_voice_derives_from_rig_and_stays_distinct_and_bounded() {
        assert_eq!(voice_species_for_pack(None), VoiceSpecies::Cat);
        for (preset, voice, expected) in [
            (RigPreset::Cat, None, VoiceSpecies::Cat),
            (RigPreset::Shiba, None, VoiceSpecies::Dog),
            (RigPreset::Mameshiba, None, VoiceSpecies::Dog),
            (RigPreset::Hamster, None, VoiceSpecies::Squeak),
            (RigPreset::Hamster, Some(RigVoice::Cat), VoiceSpecies::Cat),
            (RigPreset::Cat, Some(RigVoice::Dog), VoiceSpecies::Dog),
            (RigPreset::Cat, Some(RigVoice::Squeak), VoiceSpecies::Squeak),
        ] {
            let pack = pack_with_rig(preset, voice);
            assert_eq!(voice_species_for_pack(Some(&pack)), expected);
        }

        let mut cache = HashMap::new();
        let AudioPayload::SynthPcm(loud_meow) = resolve_worker_payload(
            SoundCue::Meow,
            Some(0.9),
            VoiceSpecies::Squeak,
            None,
            1.0,
            &mut cache,
        ) else {
            panic!("missing wav should fall back to squeak synthesis");
        };
        assert!(loud_meow.iter().all(|v| v.is_finite()));
        let loud_peak = loud_meow.iter().fold(0.0_f32, |acc, &v| acc.max(v.abs()));
        assert!(loud_peak > 0.05 && loud_peak <= 0.5);
        assert_ne!(&*loud_meow, synthesize_meow(1.0, 0.9).as_slice());
        assert_ne!(&*loud_meow, synthesize_bark(1.0, 0.9).as_slice());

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
            let squeak = synthesize_cue_for_species(cue, 1.0, VoiceSpecies::Squeak);
            let cat = synthesize_cue_for_species(cue, 1.0, VoiceSpecies::Cat);
            let dog = synthesize_cue_for_species(cue, 1.0, VoiceSpecies::Dog);
            let peak = squeak.iter().fold(0.0_f32, |acc, &v| acc.max(v.abs()));
            assert!(squeak.iter().all(|v| v.is_finite()));
            assert!(peak > 0.05 && peak <= 0.5, "cue {cue:?} peak={peak}");
            assert_ne!(squeak, cat, "Squeak vs Cat must differ for {cue:?}");
            assert_ne!(squeak, dog, "Squeak vs Dog must differ for {cue:?}");
        }

        let purr = synthesize_squeak_purr_loop(1.0);
        let roll = synthesize_squeak_roll_loop(1.0);
        let sleep = synthesize_squeak_sleep_loop(1.0);
        assert!(!purr.is_empty() && !roll.is_empty() && !sleep.is_empty());
        for loop_pcm in [&purr, &roll, &sleep] {
            assert!(loop_pcm.iter().all(|v| v.is_finite() && v.abs() <= 0.5));
        }
        assert_ne!(purr, synthesize_purr_loop(1.0));
        assert_ne!(purr, synthesize_dog_pant_loop(1.0));
        assert_ne!(roll, synthesize_roll_loop(1.0));
        assert_ne!(sleep, synthesize_sleep_loop(1.0));
    }

    #[test]
    fn worker_caches_pack_wav_bytes_and_falls_back_to_synthesis() {
        let dir = tempfile::tempdir().expect("tempdir");
        let wav = dir.path().join("meow.wav");
        std::fs::write(&wav, b"RIFF-cached").expect("write test wav");
        let mut cache = HashMap::new();

        let AudioPayload::WavBytes(bytes) = resolve_worker_payload(
            SoundCue::Meow,
            Some(0.8),
            VoiceSpecies::Cat,
            Some(&wav),
            1.0,
            &mut cache,
        ) else {
            panic!("existing wav should be used");
        };
        assert_eq!(&*bytes, b"RIFF-cached");

        std::fs::remove_file(&wav).expect("remove test wav");
        let AudioPayload::WavBytes(cached) = resolve_worker_payload(
            SoundCue::Meow,
            Some(0.8),
            VoiceSpecies::Cat,
            Some(&wav),
            1.0,
            &mut cache,
        ) else {
            panic!("cached wav should survive file removal");
        };
        assert_eq!(cached, bytes);

        let missing = dir.path().join("missing.wav");
        let AudioPayload::SynthPcm(pcm) = resolve_worker_payload(
            SoundCue::Meow,
            Some(0.8),
            VoiceSpecies::Dog,
            Some(&missing),
            1.0,
            &mut cache,
        ) else {
            panic!("missing wav should fall back to synthesis");
        };
        assert!(pcm.len() > 1000);
    }
}

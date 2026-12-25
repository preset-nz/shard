//! The open session: one rhizome document, and the engine kept in step with it
//! (epic 32, story 3).
//!
//! **The tree is the source of truth.** Every write is a rhizome edit, and
//! every edit, undo, redo and open leaves through `sync`, which hands the
//! engine only the parts of the compiled `Plan` that changed. A value drag
//! rewrites the bank and nothing else; a `ModSet` is rebuilt only when the
//! modulation changed, and a source is swapped only when a generator reads a
//! different file.
//!
//! What is played rather than edited never enters the tree: brake and
//! reverse write the arrangement's bank directly.
//!
//! **Several tracks, one voice or kit each** (epic 28). The arrangement's
//! one order holds melody and drums tracks; the *k*-th melody track plays on
//! the engine's voice *k*, the *k*-th drums track on its kit *k*
//! (`tracker::Slot`). Every voice plays its own track's patch: its values,
//! modulation and materials, handed to its own feed (`VoiceFeed`). Two
//! tracks on one patch both follow an edit to it. A kit is handed its
//! track's grid, sound, fader and lanes through its own feed (`KitFeed`;
//! the lanes are built here and swapped in, epic 49). Each lane node keeps
//! one slot of its kit for as long as it lives (`Sent::kit_slots`), so the
//! grid's order never reaches the engine. Removing
//! a track moves the later ones of its kind down a voice or kit each; the
//! fades and smoothers carry the change.
//!
//! **The current patch is what is edited, never what plays** (epic 10, epic
//! 28). Every patch-scoped command (a value, the chain, presets, links,
//! materials' wiring, the controller map) acts on it, and the patch view
//! shows it. It lives in `sent`, as `Plan::current`, and `sync` selects it
//! onto every new compile. Selecting is not an edit. With a track selected,
//! the current patch is the one that track plays, and follows it through
//! *Plays* picks, undo and redo. When the current patch goes (undoing the New
//! Patch that made it), `sync` falls back to the first track's.
//!
//! **Audition.** A selected patch no track plays loops on its own over the
//! mix, as sound scaping did, on the last voice (`AUDITION`). There is no
//! audition while all `VOICES` voices play tracks.
//!
//! **What Play plays** (`PlayMode`; epic 64, guess 1). The window's two views
//! each have their own choice, and the webview sends the one in force when
//! Play or a mode button is pressed. `Timeline` is all of the above, with a
//! place on the transport (`Place`): `Song` from the playhead to the end of
//! the last clip, `Loop` round the loop region for ever, `Once` one pass of
//! the region. `Patch` plays the current patch and nothing else, whether or
//! not a track plays it and whether or not a track is selected (Georg,
//! 2026-10-13: *"play always plays the sequencer, I can't just loop the
//! note"*): every voice and kit is handed nothing, so the fades carry them
//! out, and `AUDITION` plays the patch with its steps off, at unity, through
//! the arrangement's chain. Its `Loop` holds the note for ever with the
//! sample looping underneath (Hold holds too); its `Once` is one pass from
//! the trim start to the trim end, and then the engine stops the transport
//! itself (`Alone`). The choice and the playhead are session state in `Sent`,
//! like mute and solo: never an edit, no undo step, no unsaved mark, and not
//! in the document.
//!
//! **Mute and solo are session state, not edits** (story c). They live in
//! `Sent::mix`, by track node, so they follow a track through a reorder, a
//! removal and its undo. A press never touches the tree, so it is no undo
//! step and leaves the unsaved mark alone, like a drum machine's. Saving
//! writes them into a copy of the tree (`with_mix`), so the file carries
//! them and the live tree and its history never do; opening reads them back.
//! Each voice is handed its track's switches (`VoiceFeed::mix`), and the
//! engine lands a change on the next bar.
//!
//! **Sidechain** (roadmap row 41): who ducks a track is a reference on its
//! node to the key track's node (`set_track_duck`), resolved on every
//! compile to a place and handed to each voice and kit through its slot
//! (`hand_ducks`), so it follows the key through a reorder. Removing the key
//! clears the references to it in the same step, so undo brings both back.
//! Depth, Release and Key only are edits through `set_tracker`.
//!
//! **Global LFOs** (roadmap row 43) live in the tree beside the patches.
//! The engine has one set of them, handed over through `Voices::globals_swap`
//! whenever they change, and every voice's set follows them by id, so two
//! patches on one global move together. A patch's link to one is a binding
//! like any other: duplicating the patch keeps it on the same global, and
//! removing the global drops every patch's links to it in the same step.
//!
//! **Lock order:** `doc`, then `gesture`, then `sent`, then `decoded`, then `feeding`, then the
//! engine's hand-off slots. `pending` is a leaf, taken only under `doc`. Nothing here takes a controller lock; MIDI calls
//! in with its own locks already released. Decoding a WAV never happens under
//! `doc`: it happens before the edit that needs it.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use rhizome_core::{Edit, GestureId, NodeId, On, Ref, Tree, Value};
use rhizome_pom::{Document, FileStore, PresetRef, Store};
use serde::{Deserialize, Serialize};
use shard_dsp::arrangement::{self, TRACK_GAIN_DEFAULT};
use shard_dsp::fx::{self, Kind as Fx};
use shard_dsp::kit::{KitParams, Lane, LaneKind, KICK, MAX_LANES};
use shard_dsp::params::{GENERATORS, PARAMS};
use shard_dsp::schedule::TICKS_PER_STEP;
use shard_dsp::steps::{StepBank, BAR};
use shard_dsp::{
    Alone, Duck, DuckBank, Generator, Globals, KitBank, Mix, ModSet, ParamBank, ReadingBank,
    Schedule, StepParams, CHANNELS, KITS, VOICES,
};

use crate::clips::{
    self, ClipEdit, Named, PatternNotes, RollNote, RollNotes, Timeline, TimelineClip,
    TimelinePattern, TimelineTrack,
};
use crate::mapping::MapRef;
use crate::materials::{self, Pool, Wires, DRONE_NAME};
use crate::modulation::{self, Links, Modulation, Refused};
use crate::notes::{self, NoteEdit};
use crate::object_model::{
    self as om, arrangement_node, home, instance_of, locate, patch_node, to_value, Home, Plan,
    Shard, ShardEdit,
};
use crate::source::{self, Loaded};
use crate::tracker::{self, Slot, Track, Tracker};

/// One source buffer per generator, by `Generator::index`: a new material
/// waiting for the audio thread, or an old one it handed back.
pub type SourceSlots = [Option<Vec<f32>>; 2];

/// A material's audio by where it comes from: its file, or `None` for the
/// built-in drone. Kept when a material is removed, so undo is instant.
type Decoded = HashMap<Option<String>, Arc<Loaded>>;

/// The voice a selected patch no track plays loops on: the last one, free
/// while fewer than `VOICES` tracks play.
pub const AUDITION: usize = VOICES - 1;

/// The narrowest region, as a fraction of the file.
const MIN_REGION: f32 = 0.0002;

/// `Voices::shown` when no voice plays the current patch.
pub const NO_VOICE: usize = usize::MAX;

/// One channel's effects (epic 65): the strip of the track on a voice or kit.
pub struct StripFeed {
    /// Indexed as `PARAMS`; only the `fx.*` rows are read. Kept when the
    /// track goes, so a drums track rings out through its effects.
    pub bank: ParamBank,
    /// Whether there is a track on the channel.
    pub on: AtomicBool,
    /// Counts the tracks that have arrived on the channel: when it moves, the
    /// strip fades what the last one left and forgets it.
    pub placed: AtomicU32,
    /// The track's links to the global LFOs waiting for the audio thread,
    /// with the `placed` count of the track they are for, so one track's
    /// never move another's effects. And the set it gave back.
    pub mod_swap: Mutex<Option<(u32, ModSet)>>,
    pub mod_retired: Mutex<Option<ModSet>>,
}

impl StripFeed {
    fn new() -> Self {
        Self {
            bank: ParamBank::new(),
            on: AtomicBool::new(false),
            placed: AtomicU32::new(0),
            mod_swap: Mutex::new(None),
            mod_retired: Mutex::new(None),
        }
    }
}

/// One voice's inputs. The audio thread reads the atomics once a block, and
/// only ever tries the locks.
pub struct VoiceFeed {
    /// Its patch's values, indexed as `PARAMS`.
    pub bank: ParamBank,
    /// Whether its steps run: off for the audition's free loop. Its notes
    /// cross as `schedule_swap`.
    pub on: AtomicBool,
    /// How its generators read their materials.
    pub readings: ReadingBank,
    /// Its track's fader, as `f32` bits.
    pub gain: AtomicU32,
    /// Whether it plays. Stored after everything above, so a voice wakes on
    /// its own patch.
    pub active: AtomicBool,
    /// Its track's mute and solo, as `Mix::bits`, which the engine lands on
    /// the next bar.
    pub mix: AtomicU8,
    /// Counts the tracks that have arrived on this voice. When it moves, the
    /// mix is placed at once rather than on the bar: the switches go with
    /// their track.
    pub placed: AtomicU32,
    /// The mix the engine has applied, as `Mix::bits`, written by the audio
    /// thread: what is heard, so the scene view can show a press still
    /// waiting for its bar.
    pub heard_mix: AtomicU8,
    /// Its track's sidechain: the voice or kit that ducks it, and Key only.
    pub duck: DuckBank,
    /// Its track's own effects.
    pub strip: StripFeed,
    /// A modulation set waiting for the audio thread, and one it gave back.
    pub mod_swap: Mutex<Option<ModSet>>,
    pub mod_retired: Mutex<Option<ModSet>>,
    /// A schedule of its track's notes waiting for the audio thread, and the
    /// one it gave back.
    pub schedule_swap: Mutex<Option<Schedule>>,
    pub schedule_retired: Mutex<Option<Schedule>>,
    /// New materials waiting, by `Generator::index`, and old ones given back.
    pub swap: Mutex<SourceSlots>,
    pub retired: Mutex<SourceSlots>,
}

impl VoiceFeed {
    fn new() -> Self {
        Self {
            bank: ParamBank::new(),
            on: AtomicBool::new(StepParams::default().on),
            readings: ReadingBank::new(),
            gain: AtomicU32::new(TRACK_GAIN_DEFAULT.to_bits()),
            active: AtomicBool::new(false),
            mix: AtomicU8::new(0),
            placed: AtomicU32::new(0),
            heard_mix: AtomicU8::new(0),
            duck: DuckBank::default(),
            strip: StripFeed::new(),
            mod_swap: Mutex::new(None),
            mod_retired: Mutex::new(None),
            schedule_swap: Mutex::new(None),
            schedule_retired: Mutex::new(None),
            swap: Mutex::new([None, None]),
            retired: Mutex::new([None, None]),
        }
    }

    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }
}

/// Lane changes waiting for a kit, by slot: a lane built to go in, or none
/// to empty the slot.
pub type LaneSwaps = [Option<Option<Box<Lane>>>; MAX_LANES];
/// Lanes a kit gave back, by slot.
pub type LaneSlots = [Option<Box<Lane>>; MAX_LANES];

/// One kit's inputs (story d): its drums track's grid, sound, fader and
/// switches, read once a block, and its lanes (epic 49), whose locks the
/// audio thread only ever tries.
pub struct KitFeed {
    /// Its track's grid and sound.
    pub bank: KitBank,
    /// Its track's fader, as `f32` bits.
    pub gain: AtomicU32,
    /// Whether it plays. Stored after everything above.
    pub active: AtomicBool,
    /// Its track's mute and solo, as `VoiceFeed::mix`.
    pub mix: AtomicU8,
    /// As `VoiceFeed::placed`.
    pub placed: AtomicU32,
    /// The mix the engine has applied, as `VoiceFeed::heard_mix`.
    pub heard_mix: AtomicU8,
    /// Its track's sidechain, as `VoiceFeed::duck`.
    pub duck: DuckBank,
    /// Its track's own effects.
    pub strip: StripFeed,
    /// The slot whose hits key what it ducks: its first kick lane's, or
    /// `NO_KEY`.
    pub key: AtomicU8,
    /// Lanes built for it, waiting, and the ones it gave back.
    pub lane_swap: Mutex<LaneSwaps>,
    pub lane_retired: Mutex<LaneSlots>,
    /// A schedule of its track's hits waiting for the audio thread, and the
    /// one it gave back.
    pub schedule_swap: Mutex<Option<Schedule>>,
    pub schedule_retired: Mutex<Option<Schedule>>,
}

impl KitFeed {
    fn new() -> Self {
        Self {
            bank: KitBank::default(),
            gain: AtomicU32::new(TRACK_GAIN_DEFAULT.to_bits()),
            active: AtomicBool::new(false),
            mix: AtomicU8::new(0),
            placed: AtomicU32::new(0),
            heard_mix: AtomicU8::new(0),
            duck: DuckBank::default(),
            strip: StripFeed::new(),
            key: AtomicU8::new(KICK as u8),
            lane_swap: Mutex::new(Default::default()),
            lane_retired: Mutex::new(Default::default()),
            schedule_swap: Mutex::new(None),
            schedule_retired: Mutex::new(None),
        }
    }

    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }

    /// The slot that keys, as `Engine::set_kit_key` takes it.
    pub fn key(&self) -> Option<usize> {
        let v = self.key.load(Ordering::Relaxed);
        (v != NO_KEY).then_some(usize::from(v))
    }
}

/// `KitFeed::key` with no kick lane: nothing keys.
const NO_KEY: u8 = u8::MAX;

/// What a kit slot's lane was built to play: a synthesised drum, or a
/// material's id, trim and octave, none when its lane names no material in
/// the pool whose audio is in hand (silent). A change to any rebuilds that
/// slot alone.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Built {
    Drum(LaneKind),
    Material(Option<(u64, f32, f32, f32)>),
}

/// Every voice's and kit's feed, the transport, and which voice the UI
/// follows.
pub struct Voices {
    pub voice: [VoiceFeed; VOICES],
    /// The drums tracks' kits.
    pub kits: [KitFeed; KITS],
    /// The transport: tempo and swing. Always running.
    pub transport: StepBank,
    /// The loop region, its start and end in sixteenths in one word so they
    /// arrive together; 0 is none.
    region: AtomicU64,
    /// Where Play begins, in sixteenths.
    start: AtomicU64,
    /// The sixteenth the transport ends at, or `NO_STEP`.
    end: AtomicU64,
    /// A seek the audio thread has yet to take, or `NO_STEP`.
    seek: AtomicU64,
    /// What Play plays, as `Alone::bits`.
    pub alone: AtomicU8,
    /// The voice playing the current patch, whose heard values, playhead and
    /// grains the patch view shows, or `NO_VOICE`.
    pub shown: AtomicUsize,
    /// The channel of the selected track, whose effects' heard values its
    /// card shows, or `NO_VOICE`.
    pub shown_strip: AtomicUsize,
    /// The global LFOs waiting for the audio thread, and the set it gave
    /// back. One pair for the engine, not one per voice.
    pub globals_swap: Mutex<Option<Globals>>,
    pub globals_retired: Mutex<Option<Globals>>,
}

impl Voices {
    pub fn new() -> Self {
        Self {
            voice: std::array::from_fn(|_| VoiceFeed::new()),
            kits: std::array::from_fn(|_| KitFeed::new()),
            transport: StepBank::new(Tracker::default().transport()),
            region: AtomicU64::new(0),
            start: AtomicU64::new(0),
            end: AtomicU64::new(NO_STEP),
            seek: AtomicU64::new(NO_STEP),
            alone: AtomicU8::new(Alone::Song.bits()),
            shown: AtomicUsize::new(NO_VOICE),
            shown_strip: AtomicUsize::new(NO_VOICE),
            globals_swap: Mutex::new(None),
            globals_retired: Mutex::new(None),
        }
    }

    pub fn set_region(&self, region: Option<(u64, u64)>) {
        let word = region.map_or(0, |(from, to)| {
            from.min(u32::MAX.into()) << 32 | to.min(u32::MAX.into())
        });
        self.region.store(word, Ordering::Relaxed);
    }

    /// The loop region, as `Engine::set_region` takes it.
    pub fn region(&self) -> Option<(u64, u64)> {
        let word = self.region.load(Ordering::Relaxed);
        (word != 0).then_some((word >> 32, word & u64::from(u32::MAX)))
    }

    fn set_place(&self, place: Place) {
        self.set_region(place.region);
        self.start.store(place.start, Ordering::Relaxed);
        self.end
            .store(place.end.unwrap_or(NO_STEP), Ordering::Relaxed);
    }

    /// Where Play begins, as `Engine::set_song_place` takes it.
    pub fn start(&self) -> u64 {
        self.start.load(Ordering::Relaxed)
    }

    /// The transport's end, as `Engine::set_song_end` takes it.
    pub fn end(&self) -> Option<u64> {
        Some(self.end.load(Ordering::Relaxed)).filter(|s| *s != NO_STEP)
    }

    /// The seek asked for since the last call, for `Engine::seek`.
    pub fn take_seek(&self) -> Option<u64> {
        Some(self.seek.swap(NO_STEP, Ordering::Relaxed)).filter(|s| *s != NO_STEP)
    }

    /// Locks every hand-off slot once. On macOS a mutex's first lock
    /// allocates, so this runs before the stream starts and the audio thread
    /// only ever meets primed locks.
    pub fn prime(&self) {
        for v in &self.voice {
            drop(lock(&v.mod_swap));
            drop(lock(&v.mod_retired));
            drop(lock(&v.schedule_swap));
            drop(lock(&v.schedule_retired));
            drop(lock(&v.swap));
            drop(lock(&v.retired));
        }
        for k in &self.kits {
            drop(lock(&k.lane_swap));
            drop(lock(&k.lane_retired));
            drop(lock(&k.schedule_swap));
            drop(lock(&k.schedule_retired));
        }
        for s in self.strips() {
            drop(lock(&s.mod_swap));
            drop(lock(&s.mod_retired));
        }
        drop(lock(&self.globals_swap));
        drop(lock(&self.globals_retired));
    }

    /// Frees what the audio thread gave back: every voice's source buffers
    /// and modulation set, every kit's lanes, and the global LFOs. Off the
    /// audio thread, which takes no new set while a retired one waits.
    pub fn collect_retired(&self) {
        for v in &self.voice {
            drop(std::mem::take(&mut *lock(&v.retired)));
            drop(lock(&v.mod_retired).take());
            drop(lock(&v.schedule_retired).take());
        }
        for k in &self.kits {
            drop(std::mem::take(&mut *lock(&k.lane_retired)));
            drop(lock(&k.schedule_retired).take());
        }
        for s in self.strips() {
            drop(lock(&s.mod_retired).take());
        }
        drop(lock(&self.globals_retired).take());
    }

    /// Every channel's strip feed, the voices' then the kits'.
    pub fn strips(&self) -> impl Iterator<Item = &StripFeed> {
        self.voice
            .iter()
            .map(|f| &f.strip)
            .chain(self.kits.iter().map(|f| &f.strip))
    }

    /// The selected track's channel, if it is heard.
    pub fn shown_strip(&self) -> Option<usize> {
        Some(self.shown_strip.load(Ordering::Acquire)).filter(|c| *c < CHANNELS)
    }

    /// The voice the patch view follows, if one plays the current patch.
    pub fn shown(&self) -> Option<usize> {
        Some(self.shown.load(Ordering::Acquire)).filter(|i| *i < VOICES)
    }

    /// The applied mix of the voice or kit at `slot`.
    pub fn heard_mix(&self, slot: Slot) -> Mix {
        let bits = match slot {
            Slot::Melody(k) => self.voice.get(k).map(|v| &v.heard_mix),
            Slot::Drums(k) => self.kits.get(k).map(|v| &v.heard_mix),
        };
        bits.map(|b| Mix::from_bits(b.load(Ordering::Acquire)))
            .unwrap_or_default()
    }
}

impl Default for Voices {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the session hands things to the engine and the UI.
pub struct Feeds {
    /// The current patch's values, for the patch view, the controllers and
    /// the preview. The audio thread never reads it: each voice has its own.
    pub bank: Arc<ParamBank>,
    pub arrangement: Arc<ParamBank>,
    /// The selected track's effect rows, for the window, as `bank` is the
    /// current patch's. Indexed as `PARAMS`; all defaults with none selected.
    pub track: Arc<ParamBank>,
    pub voices: Arc<Voices>,
}

/// What a voice was last handed.
#[derive(Clone, Debug, Default, PartialEq)]
struct Voiced {
    /// The patch it plays, or none while it is switched out.
    patch: Option<NodeId>,
    values: Vec<f32>,
    modulation: Modulation,
    wires: Wires,
    /// Whether its steps run.
    on: bool,
    /// Its track's notes, built.
    schedule: Option<Schedule>,
    gain: f32,
}

/// What a kit was last handed: its track's hits built as a schedule, its
/// sound and fader, or none while it is switched out.
type KitVoiced = Option<(Schedule, KitParams, f32)>;

/// A track's mute and solo, as the session holds them, and what else it
/// keeps the same way: saved, and never an edit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TrackMix {
    pub mute: bool,
    pub solo: bool,
    /// Whether its clips draw their notes (epic 64). Nothing heard.
    pub preview: bool,
}

/// A track's mute and solo as pressed, and as the engine applies them: they
/// differ while a press waits for its bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct MixState {
    pub mute: bool,
    pub solo: bool,
    pub heard_mute: bool,
    pub heard_solo: bool,
}

/// What Play plays on the timeline, the Track view's choice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimelinePlay {
    /// From the playhead to the end of the last clip.
    Song,
    /// Round the loop region for ever.
    #[default]
    Loop,
    /// One pass of the loop region.
    Once,
}

/// What Play plays of the current patch alone, the Patch view's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PatchPlay {
    /// Its note held for ever, the sample looping.
    Loop,
    /// One pass from the trim start to the trim end, and then the transport
    /// stops by itself.
    Once,
}

/// What Play plays: the timeline, or the current patch on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayMode {
    /// Every track plays its own patch (and a selected patch no track plays
    /// loops over them).
    Timeline(TimelinePlay),
    Patch(PatchPlay),
}

impl Default for PlayMode {
    /// The timeline round its loop, as an old session always played.
    fn default() -> Self {
        PlayMode::Timeline(TimelinePlay::Loop)
    }
}

impl PlayMode {
    /// What the engine is asked to do.
    pub fn alone(self) -> Alone {
        match self {
            PlayMode::Timeline(_) => Alone::Song,
            PlayMode::Patch(PatchPlay::Loop) => Alone::Loop,
            PlayMode::Patch(PatchPlay::Once) => Alone::Once,
        }
    }

    /// Whether the current patch plays by itself.
    pub fn is_alone(self) -> bool {
        matches!(self, PlayMode::Patch(_))
    }
}

/// No end, or no seek: further than any song reaches.
const NO_STEP: u64 = u64::MAX;

/// Where the transport starts, goes round and ends, in sixteenths.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    start: u64,
    region: Option<(u64, u64)>,
    end: Option<u64>,
}

/// The place `mode` gives the transport, with the loop region, the step the
/// last clip ends at, and the playhead.
fn place(mode: PlayMode, region: Option<(u64, u64)>, song_end: u64, playhead: u64) -> Place {
    let (start, region, end) = match mode {
        // A patch on its own has no steps a jump would move, and the tracks
        // keep their place round the region under it.
        PlayMode::Patch(_) => (0, region, None),
        PlayMode::Timeline(TimelinePlay::Song) => (playhead, None, Some(song_end)),
        PlayMode::Timeline(TimelinePlay::Loop) => {
            let start = match region {
                Some((from, to)) if playhead >= to => from,
                _ => playhead,
            };
            (start, region, None)
        }
        PlayMode::Timeline(TimelinePlay::Once) => {
            (region.map_or(playhead, |r| r.0), None, region.map(|r| r.1))
        }
    };
    Place { start, region, end }
}

/// The plan the engine was handed, what each voice was, and what the scene
/// view has selected.
struct Sent {
    plan: Plan,
    /// What Play plays. Session state, not the document's.
    play_mode: PlayMode,
    /// Where `Song` and `Loop` begin, in sixteenths, on a bar. Never saved.
    playhead: u64,
    voices: [Voiced; VOICES],
    /// The track selected in the scene view, or none with a patch selected.
    selected_track: Option<usize>,
    /// The clip selected on the timeline, whose pattern its track's steps
    /// show. Like the selected track, never saved and no undo step.
    selected_clip: Option<NodeId>,
    /// The page shown of a pattern too long to show whole: the pattern, and
    /// a step on the page. It goes when another pattern is shown.
    page: Option<(NodeId, u32)>,
    /// What each kit was handed, the lanes it was built, by slot, and the
    /// lane node each slot is held by.
    kits: [KitVoiced; KITS],
    kit_lanes: [[Option<Built>; MAX_LANES]; KITS],
    kit_slots: [[Option<NodeId>; MAX_LANES]; KITS],
    /// Every track's node, in the arrangement's order, and where each plays.
    tracks: Vec<NodeId>,
    slots: Vec<Slot>,
    /// Mute, solo and Preview by track node. Kept for a removed track, so undoing
    /// the removal brings its switches back; emptied only by open and new.
    mix: HashMap<NodeId, TrackMix>,
    /// The track each voice and kit was last handed the switches of.
    voice_tracks: [Option<NodeId>; VOICES],
    kit_tracks: [Option<NodeId>; KITS],
    /// What each channel's strip was last handed.
    strips: [StripSent; CHANNELS],
}

/// The track whose effects a channel's strip was last handed, their values
/// and their links. All stay when the track goes: its strip rings out with them.
#[derive(Default)]
struct StripSent {
    track: Option<NodeId>,
    values: Vec<f32>,
    links: Links,
}

/// What a load could not take as written. Surfaced rather than logged, because
/// a half-applied document and a clean one must not look the same.
#[derive(Serialize, Default, Debug, Clone)]
pub struct LoadReport {
    pub applied: usize,
    /// What the file held that this build could not take.
    pub unknown: Vec<String>,
    pub sample_path: Option<String>,
    /// Set when a material a generator reads could not be found.
    pub sample_missing: bool,
    /// LFOs and links the engine could not use. They stay in the document.
    pub refused: Vec<Refused>,
    /// The name of a controller map the patch wanted and this Mac lacks.
    pub map_missing: Option<String>,
    /// Set when the file was an older format and was upgraded as it opened
    /// (`crate::upgrade`). Nothing shows it yet; the file on disk is as it was
    /// until the next save.
    pub upgraded: bool,
}

/// A patch as the scene view lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PatchInfo {
    /// Its runtime id, for `select_patch`.
    pub id: u64,
    pub name: String,
    /// The patch the engine plays and every patch command acts on.
    pub current: bool,
    /// Whether any track plays it.
    pub played: bool,
    /// Looping on its own over the mix: selected, and played by no track.
    pub auditioned: bool,
    /// Whether Delete may take it: not the last patch, and played by no
    /// track.
    pub deletable: bool,
}

/// What applying a preset did.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct ApplyReport {
    pub applied: usize,
    /// Values in the preset this node no longer has.
    pub unknown: Vec<String>,
    /// Values the preset's links were on, left unlinked because the link
    /// followed an LFO in another patch; the rest of the preset applied.
    pub other_patch: Vec<String>,
    /// This node's links the engine could not use.
    pub refused: Vec<Refused>,
}

/// The session's files: plain files, written atomically as `FileStore`
/// writes them, except that a save hands over the text to write in place of
/// the live tree's, the tree with its mutes and solos (`Session::save`).
/// Shared with the session, which sets the text just before saving.
///
/// A read upgrades an older file's text before rhizome parses it
/// (`crate::upgrade`), and says so in the flag it shares with the session.
/// The file on disk stays as it was until the next save.
struct MixedStore(Arc<Mutex<Option<String>>>, Arc<AtomicBool>);

impl Store for MixedStore {
    fn read(&self, path: &Path) -> std::io::Result<String> {
        let text = FileStore.read(path)?;
        let upgraded = crate::upgrade::upgrade(&text)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        self.1.store(upgraded != text, Ordering::Relaxed);
        Ok(upgraded)
    }

    fn write(&mut self, path: &Path, text: &str) -> std::io::Result<()> {
        let mixed = lock(&self.0).take();
        FileStore.write(path, mixed.as_deref().unwrap_or(text))
    }
}

/// A gesture rhizome has open, and the envelope it edits.
struct Open {
    id: GestureId,
    envelope: u64,
}

pub struct Session {
    doc: Mutex<Document<Shard>>,
    /// The plan as last handed over, selected onto the current patch, and
    /// what each voice was handed.
    sent: Mutex<Sent>,
    decoded: Mutex<Decoded>,
    /// What each voice's generators were last sent, by `Generator::index`: a
    /// source key, or `None` for silence.
    feeding: Mutex<[[Option<Option<String>>; 2]; VOICES]>,
    feeds: Feeds,
    sample_rate: f32,
    /// The envelope gesture in progress, if any. Its id cannot cross IPC, so
    /// it sits here. **Lock order:** `doc`, then `gesture`, then the rest. It
    /// is taken only with `doc` held, and only for the length of a read or a
    /// take, never across `sync`.
    gesture: Mutex<Option<Open>>,
    /// Which `Untitled-N` this is, while it has no file.
    untitled: AtomicU32,
    /// Told after every edit, undo, redo, open, new and save, with every lock
    /// released: the menu's Undo title and the window's unsaved mark follow.
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// The text the next save writes, the tree with its mutes and solos
    /// (`MixedStore`).
    pending: Arc<Mutex<Option<String>>>,
    /// Whether the last file read was upgraded (`MixedStore`).
    upgraded: Arc<AtomicBool>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// A parameter's name, for an undo label: "Set Cutoff".
fn name_of(id: &str) -> &'static str {
    let id = id.strip_prefix(om::TRACK_PREFIX).unwrap_or(id);
    PARAMS
        .iter()
        .chain(arrangement::params())
        .find(|p| p.id == id)
        .map_or("value", |p| p.name)
}

/// A row's or effect's name in an undo label's title case: "Low cut" is
/// "Low Cut", "Ping-pong" is "Ping-Pong".
pub(crate) fn title_case(name: &str) -> String {
    let mut start = true;
    name.chars()
        .map(|c| {
            let c = if start { c.to_ascii_uppercase() } else { c };
            start = c == ' ' || c == '-';
            c
        })
        .collect()
}

/// A generator's name as the patch view shows it, for an undo label: "Add
/// Granular". The plain sample is "Sample" there, not its switch's
/// "Material".
fn generator_label(kind: &str) -> &'static str {
    match kind {
        "material" => "Sample",
        _ => name_of(&format!("{kind}.on")),
    }
}

impl Session {
    /// A new session at its defaults, handed to the engine whole.
    pub fn new(feeds: Feeds, drone: Arc<Loaded>, sample_rate: f32) -> Result<Self, String> {
        let pending = Arc::new(Mutex::new(None));
        let upgraded = Arc::new(AtomicBool::new(false));
        let doc = Document::<Shard>::new(MixedStore(Arc::clone(&pending), Arc::clone(&upgraded)))
            .map_err(err)?;
        let session = Self {
            doc: Mutex::new(doc),
            sent: Mutex::new(Sent {
                plan: Plan::default(),
                play_mode: PlayMode::default(),
                playhead: 0,
                voices: std::array::from_fn(|_| Voiced::default()),
                kits: std::array::from_fn(|_| None),
                kit_lanes: [[None; MAX_LANES]; KITS],
                kit_slots: [[None; MAX_LANES]; KITS],
                selected_track: None,
                selected_clip: None,
                page: None,
                tracks: Vec::new(),
                slots: Vec::new(),
                mix: HashMap::new(),
                voice_tracks: [None; VOICES],
                kit_tracks: [None; KITS],
                strips: std::array::from_fn(|_| StripSent::default()),
            }),
            decoded: Mutex::new([(None, drone)].into()),
            feeding: Mutex::new(std::array::from_fn(|_| [None, None])),
            feeds,
            sample_rate,
            gesture: Mutex::new(None),
            untitled: AtomicU32::new(1),
            changed: OnceLock::new(),
            pending,
            upgraded,
        };
        session.sync(&lock(&session.doc), true);
        Ok(session)
    }

    /// Sets what is told after every change. Once; a second call is ignored.
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.changed.set(Box::new(f));
    }

    /// Tells whoever listens. Never call it holding a lock of this session's.
    fn changed(&self) {
        if let Some(f) = self.changed.get() {
            f();
        }
    }

    /// Hands the engine what changed since the last hand-over, or everything.
    /// The current patch stays current while it exists, and follows the
    /// selected track; `all` (a new or opened document) starts on the patch
    /// the first track plays.
    fn sync(&self, doc: &Document<Shard>, all: bool) {
        let mut sent = lock(&self.sent);
        let mut plan = doc.projection().clone();
        if let Some(current) = sent.plan.current.filter(|_| !all) {
            // A patch that has gone leaves the plan on the first track's.
            plan.select(current);
        }
        // A selected track stays selected by its place, as the webview keeps
        // it, brought within the tracks there are.
        let tracks = plan.tracker.tracks.len();
        sent.selected_track = sent.selected_track.map(|t| t.min(tracks.saturating_sub(1)));
        if let Some(Some(p)) = sent.selected_track.and_then(|t| plan.track_patches.get(t)) {
            plan.select(*p);
        }
        // The selected clip's track shows that clip's pattern. A clip that
        // has gone, deleted or undone away, is selected no more.
        sent.selected_clip = sent
            .selected_clip
            .filter(|c| !all && show_clip(&mut plan, doc.tree(), *c));
        // The page holds while its pattern is shown, within its length.
        let tempo = plan.tracker.tempo;
        sent.page = sent.page.filter(|_| !all).and_then(|(pattern, first)| {
            let track = plan
                .tracker
                .tracks
                .iter_mut()
                .find(|t| t.shown == Some(pattern))?;
            track.turn(first, tempo);
            Some((pattern, track.first))
        });
        if all || plan.patch != sent.plan.patch {
            plan.write_patch(&self.feeds.bank);
        }
        if all || plan.arrangement != sent.plan.arrangement {
            plan.write_arrangement(&self.feeds.arrangement);
        }
        let voices = &self.feeds.voices;
        if all || plan.tracker != sent.plan.tracker {
            voices.transport.store(&plan.tracker.transport());
        }
        // A new or opened document starts at bar 1.
        if all {
            sent.playhead = 0;
            voices.seek.store(NO_STEP, Ordering::Relaxed);
        }
        voices.set_place(place(
            sent.play_mode,
            plan.region,
            plan.tracker.end_step(),
            sent.playhead,
        ));
        // The global LFOs before the voices, so a voice's new link to a new
        // global finds it in the same block.
        if all || plan.globals != sent.plan.globals {
            *lock(&voices.globals_swap) = Some(plan.global_set().0);
        }
        let materials = all || plan.pool.materials != sent.plan.pool.materials;
        let next = voicing(&plan, sent.selected_track, sent.play_mode);
        for (i, want) in next.into_iter().enumerate() {
            self.hand(i, &want, &sent.voices[i], all, materials, &plan);
            sent.voices[i] = want;
        }
        for k in 0..KITS {
            // Its track's lanes, each in the slot it holds, whatever plays:
            // the patch on its own keeps them.
            let nodes = plan.kit_lanes.get(k).map(Vec::as_slice).unwrap_or(&[]);
            let slots = assign_slots(&mut sent.kit_slots[k], nodes);
            let mut built = [None; MAX_LANES];
            let mut key = None;
            if let Some(kit) = plan.tracker.drums().nth(k).and_then(|t| t.drums.as_ref()) {
                for (lane, &v) in kit.lanes.iter().zip(&slots) {
                    built[v] = tracker::lane_kind(&lane.kind).map(|kind| match kind {
                        LaneKind::Material => Built::Material(
                            lane.material
                                .and_then(|id| plan.pool.get(id))
                                .filter(|m| lock(&self.decoded).contains_key(&m.path))
                                .map(|m| (m.id, m.trim_start, m.trim_end, m.octave)),
                        ),
                        drum => Built::Drum(drum),
                    });
                    if key.is_none() && built[v] == Some(Built::Drum(LaneKind::Kick)) {
                        key = Some(v);
                    }
                }
            }
            // On its own, the patch is all that plays: no kit is handed a
            // track, so each fades out.
            let want = plan
                .tracker
                .kit(k, &slots)
                .filter(|_| !sent.play_mode.is_alone());
            let mut lanes = sent.kit_lanes[k];
            self.hand_kit(
                k,
                &want,
                &sent.kits[k],
                all,
                &mut lanes,
                (built, key),
                &plan.pool,
            );
            sent.kit_lanes[k] = lanes;
            sent.kits[k] = want;
        }
        sent.tracks = om::tracks(doc.tree()).iter().map(|t| t.id()).collect();
        sent.slots = plan.tracker.slots();
        self.hand_mix(&mut sent, all);
        self.hand_strips(&mut sent, &plan, all);
        self.hand_ducks(&plan.tracker, sent.play_mode.is_alone());
        let shown = sent
            .voices
            .iter()
            .position(|v| v.patch.is_some() && v.patch == plan.current)
            .unwrap_or(NO_VOICE);
        voices.shown.store(shown, Ordering::Release);
        sent.plan = plan;
    }

    /// Hands voice `i` what differs from what it was last handed (`was`), or
    /// everything. Switched in last, so it wakes on its own patch.
    fn hand(&self, i: usize, want: &Voiced, was: &Voiced, all: bool, materials: bool, plan: &Plan) {
        let pool = &plan.pool;
        let feed = &self.feeds.voices.voice[i];
        if want.patch.is_none() {
            if all || was.patch.is_some() {
                feed.active.store(false, Ordering::Release);
            }
            return;
        }
        if all || want.values != was.values {
            om::write_values(&want.values, &feed.bank);
        }
        if all || want.modulation != was.modulation || was.patch.is_none() {
            *lock(&feed.mod_swap) = Some(want.modulation.build(&plan.globals).0);
        }
        if all || materials || want.wires != was.wires || was.patch.is_none() {
            self.send_pool(i, pool, want.wires);
        }
        // The notes are built on the command thread and swapped in only when
        // they differ, so an edit elsewhere never makes the cursor look again.
        if all || want.schedule != was.schedule {
            if let Some(schedule) = &want.schedule {
                *lock(&feed.schedule_swap) = Some(schedule.clone());
            }
        }
        if all || want.on != was.on {
            feed.on.store(want.on, Ordering::Relaxed);
        }
        if all || want.gain != was.gain {
            feed.gain.store(want.gain.to_bits(), Ordering::Relaxed);
        }
        if all || was.patch.is_none() {
            feed.active.store(true, Ordering::Release);
        }
    }

    /// Hands kit `k` its drums track's grid, sound and fader where they
    /// differ from what it was last handed (`was`), or everything. Switched
    /// in last; switched out when no drums track is there.
    ///
    /// Its lanes (`built`, by slot) are built here, off the audio thread,
    /// only for a slot whose lane differs from the one it was built
    /// (`lanes`), so an edit, a file opened or the patch played alone never
    /// cuts a lane ringing. A slot no lane holds any more is emptied: every
    /// one, when its track goes. The engine empties it once the kit is quiet
    /// (`crate::hand_over`), so a removed track rings out. Its first kick
    /// lane (`key`, its slot) keys what it ducks. A material lane is built
    /// from `pool`.
    #[allow(clippy::too_many_arguments)]
    fn hand_kit(
        &self,
        k: usize,
        want: &KitVoiced,
        was: &KitVoiced,
        all: bool,
        lanes: &mut [Option<Built>; MAX_LANES],
        (built, key): ([Option<Built>; MAX_LANES], Option<usize>),
        pool: &Pool,
    ) {
        let feed = &self.feeds.voices.kits[k];
        let Some((schedule, params, gain)) = want else {
            if all || was.is_some() {
                feed.active.store(false, Ordering::Release);
            }
            self.build_lanes(feed, lanes, built, pool);
            return;
        };
        self.build_lanes(feed, lanes, built, pool);
        feed.key
            .store(key.map_or(NO_KEY, |v| v as u8), Ordering::Relaxed);
        if all || want != was {
            // The audio thread plays the schedule, built on this thread, and
            // reads the sound from the bank each block.
            if all || was.as_ref().is_none_or(|w| w.0 != *schedule) {
                *lock(&feed.schedule_swap) = Some(schedule.clone());
            }
            feed.bank.store(params);
            feed.gain.store(gain.to_bits(), Ordering::Relaxed);
        }
        if all || was.is_none() {
            feed.active.store(true, Ordering::Release);
        }
    }

    /// A lane built for each slot of kit `feed` whose lane (`built`) differs
    /// from the one it has (`lanes`), or the slot emptied. A material lane
    /// takes its material's samples, decoded, from `pool`; one whose
    /// material has gone or is not read is built silent.
    fn build_lanes(
        &self,
        feed: &KitFeed,
        lanes: &mut [Option<Built>; MAX_LANES],
        built: [Option<Built>; MAX_LANES],
        pool: &Pool,
    ) {
        if built != *lanes {
            // Built before the swap is locked: a material is copied whole.
            let changed: Vec<_> = (0..MAX_LANES)
                .filter(|&v| built[v] != lanes[v])
                .map(|v| (v, built[v].map(|b| self.build_lane(b, pool))))
                .collect();
            let mut swap = lock(&feed.lane_swap);
            for (v, lane) in changed {
                swap[v] = Some(lane);
            }
            *lanes = built;
        }
    }

    /// The lane `b` says, built here, off the audio thread.
    fn build_lane(&self, b: Built, pool: &Pool) -> Box<Lane> {
        match b {
            Built::Drum(kind) => Lane::new(kind, self.sample_rate),
            Built::Material(m) => {
                let samples = m
                    .and_then(|(id, ..)| pool.get(id))
                    .and_then(|m| lock(&self.decoded).get(&m.path).cloned())
                    .map(|l| l.samples.clone())
                    .unwrap_or_default();
                let (start, end, octave) = m.map_or((0.0, 1.0, 0.0), |(_, s, e, o)| (s, e, o));
                Lane::material(samples, start, end, octave)
            }
        }
    }

    /// Every voice's and kit's mute and solo: each track's on the voice or
    /// kit its slot names, and the ones no track plays (the audition loop
    /// among them) safe from solos. One whose track changed (or every one,
    /// with `all`) has its switches placed at once; otherwise the engine
    /// lands the change on the bar.
    fn hand_mix(&self, sent: &mut Sent, all: bool) {
        let mut voice_tracks = [None; VOICES];
        let mut kit_tracks = [None; KITS];
        // On its own, no voice is a track's: the patch is heard whatever a
        // track is muted or soloed to.
        let tracks = if sent.play_mode.is_alone() {
            &[][..]
        } else {
            &sent.tracks[..]
        };
        for (node, slot) in tracks.iter().zip(&sent.slots) {
            match *slot {
                Slot::Melody(k) if k < VOICES => voice_tracks[k] = Some(*node),
                Slot::Drums(k) if k < KITS => kit_tracks[k] = Some(*node),
                _ => {}
            }
        }
        let mix_of = |track: Option<NodeId>| match track {
            Some(t) => {
                let m = sent.mix.get(&t).copied().unwrap_or_default();
                Mix {
                    mute: m.mute,
                    solo: m.solo,
                    solo_safe: false,
                }
            }
            None => Mix {
                solo_safe: true,
                ..Mix::default()
            },
        };
        let voices = &self.feeds.voices;
        for (i, track) in voice_tracks.into_iter().enumerate() {
            let feed = &voices.voice[i];
            feed.mix.store(mix_of(track).bits(), Ordering::Release);
            if all || sent.voice_tracks[i] != track {
                feed.placed.fetch_add(1, Ordering::Release);
                sent.voice_tracks[i] = track;
            }
        }
        for (k, track) in kit_tracks.into_iter().enumerate() {
            let feed = &voices.kits[k];
            feed.mix.store(mix_of(track).bits(), Ordering::Release);
            if all || sent.kit_tracks[k] != track {
                feed.placed.fetch_add(1, Ordering::Release);
                sent.kit_tracks[k] = track;
            }
        }
    }

    /// Every channel's effects: the track's on the voice or kit its slot
    /// names, written where they differ from what was last written; none on
    /// the ones no track plays (the audition among them). Then the selected
    /// track's rows for the window.
    fn hand_strips(&self, sent: &mut Sent, plan: &Plan, all: bool) {
        let mut on: [Option<usize>; CHANNELS] = [None; CHANNELS];
        // On its own, the patch is heard without any track's effects.
        if !sent.play_mode.is_alone() {
            for (place, slot) in sent.slots.iter().enumerate() {
                match *slot {
                    Slot::Melody(k) if k < VOICES => on[k] = Some(place),
                    Slot::Drums(k) if k < KITS => on[VOICES + k] = Some(place),
                    _ => {}
                }
            }
        }
        let voices = &self.feeds.voices;
        let shown = on
            .iter()
            .position(|p| p.is_some() && *p == sent.selected_track);
        for ((feed, was), place) in voices.strips().zip(&mut sent.strips).zip(on) {
            // A new or opened document's nodes are not the last one's.
            if all {
                *was = StripSent::default();
            }
            let track = place.and_then(|p| {
                Some((
                    *sent.tracks.get(p)?,
                    plan.track_values.get(p)?,
                    plan.track_links.get(p)?,
                ))
            });
            let Some((node, values, links)) = track else {
                feed.on.store(false, Ordering::Release);
                continue;
            };
            let arrives = all || was.track != Some(node);
            // A new track's links before it, marked as its own: the engine
            // drops the last track's as it lands and takes these with it.
            if arrives || was.links != *links {
                let placed = feed.placed.load(Ordering::Acquire);
                let set = Modulation {
                    links: links.clone(),
                    ..Default::default()
                }
                .build(&plan.globals)
                .0;
                *lock(&feed.mod_swap) = Some((placed.wrapping_add(u32::from(arrives)), set));
                was.links.clone_from(links);
            }
            // Before the values, so the engine never takes another track's as
            // this one's edit.
            if arrives {
                feed.placed.fetch_add(1, Ordering::AcqRel);
                was.track = Some(node);
                was.values.clear();
            }
            if was.values != *values {
                om::write_values(values, &feed.bank);
                was.values.clone_from(values);
            }
            feed.on.store(true, Ordering::Release);
        }
        voices
            .shown_strip
            .store(shown.unwrap_or(NO_VOICE), Ordering::Release);
        match sent.selected_track.and_then(|t| plan.track_values.get(t)) {
            Some(values) => om::write_values(values, &self.feeds.track),
            None => {
                for (i, def) in PARAMS.iter().enumerate() {
                    self.feeds.track.set(i, def.default);
                }
            }
        }
    }

    /// Every voice's and kit's sidechain: each track's on the voice or kit
    /// its slot names, its key mapped the same way; none on the ones no
    /// track plays (the audition among them). Atomics only, so all of it
    /// every time.
    fn hand_ducks(&self, tracker: &Tracker, alone: bool) {
        let mut voice = [Duck::default(); VOICES];
        let mut kit = [Duck::default(); KITS];
        // On its own, nothing ducks the patch.
        let ducks = if alone { Vec::new() } else { tracker.ducks() };
        for (slot, duck) in ducks {
            match slot {
                Slot::Melody(k) if k < VOICES => voice[k] = duck,
                Slot::Drums(k) if k < KITS => kit[k] = duck,
                _ => {}
            }
        }
        let voices = &self.feeds.voices;
        for (feed, d) in voices.voice.iter().zip(&voice) {
            feed.duck.store(d);
        }
        for (feed, d) in voices.kits.iter().zip(&kit) {
            feed.duck.store(d);
        }
    }

    /// The patch every patch-scoped command acts on. Takes `sent`, so call it
    /// holding `doc` or nothing, never `sent`.
    fn current(&self) -> Option<NodeId> {
        lock(&self.sent).plan.current
    }

    /// Voice `i`'s readings, and a new source only for a generator whose file
    /// changed. Never decodes: a material not yet decoded is silent.
    fn send_pool(&self, i: usize, pool: &Pool, wires: Wires) {
        let decoded = lock(&self.decoded);
        let mut feeding = lock(&self.feeding);
        let feed = &self.feeds.voices.voice[i];
        let mut readings = [shard_dsp::Reading::default(); 2];
        for g in Generator::ALL {
            let m = wires.get(g).and_then(|id| pool.get(id));
            let key = m
                .map(|m| m.path.clone())
                .filter(|k| decoded.contains_key(k));
            if let (Some(m), Some(_)) = (m, &key) {
                readings[g.index()] = m.reading();
            }
            if feeding[i][g.index()] != key {
                // Silence is an empty buffer, which allocates nothing.
                let samples = key
                    .as_ref()
                    .and_then(|k| decoded.get(k))
                    .map(|l| l.samples.clone())
                    .unwrap_or_default();
                lock(&feed.swap)[g.index()] = Some(samples);
                feeding[i][g.index()] = key;
            }
        }
        feed.readings.store(readings[0], readings[1]);
    }

    /// Runs `f` as one edit, coalesced with the last one under the same key,
    /// and syncs. Answers its value and whether anything changed.
    pub fn edit<T>(
        &self,
        label: &str,
        coalesce: Option<&str>,
        f: impl FnOnce(&mut Edit<'_>) -> rhizome_core::Result<T>,
    ) -> Result<(T, bool), String> {
        let mut doc = lock(&self.doc);
        let result = match coalesce {
            Some(key) => doc.edit_coalesced(label, key, f),
            None => doc.edit(label, f),
        };
        let (value, commit) = result.map_err(err)?;
        if commit.is_some() {
            self.sync(&doc, false);
        }
        drop(doc);
        if commit.is_some() {
            self.changed();
        }
        Ok((value, commit.is_some()))
    }

    /// Runs `f` on the document inside one gesture named `label`: every
    /// edit it makes is one undo step together, and the engine hears the
    /// result once, at the end. For writes that arrive as a batch, such as
    /// an agent's reply, run as commands (`object_model::commands`). The
    /// document stays locked throughout, so no other edit can join the
    /// gesture; keep `f` short, and never wait on anything slow inside it.
    /// An open envelope gesture ends first, as its own step. When `f` fails,
    /// everything it did is taken back and no step is left.
    pub fn batch<T>(
        &self,
        label: &str,
        f: impl FnOnce(&mut Document<Shard>) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut doc = lock(&self.doc);
        self.end_gesture(&mut doc);
        let g = doc.begin(label).map_err(err)?;
        let out = f(&mut doc);
        let closed = match &out {
            Ok(_) => doc.end(g).map_err(err),
            Err(_) => doc.cancel(g).map(|_| ()).map_err(err),
        };
        self.sync(&doc, false);
        drop(doc);
        self.changed();
        closed?;
        out
    }

    /// The track the tracker shows, if one is selected: what a write that
    /// names no track means.
    pub fn selected_track(&self) -> Option<usize> {
        lock(&self.sent).selected_track
    }

    /// Reads the document.
    pub fn read<T>(&self, f: impl FnOnce(&Document<Shard>) -> T) -> T {
        f(&lock(&self.doc))
    }

    /// What the engine was last handed, selected onto the current patch.
    pub fn plan(&self) -> Plan {
        lock(&self.sent).plan.clone()
    }

    /// The notes voice `i` was last handed, built, and whether its steps
    /// run; none while it is switched out.
    #[cfg(test)]
    pub(crate) fn handed_voice(&self, i: usize) -> Option<(bool, Schedule)> {
        let v = &lock(&self.sent).voices[i];
        v.patch.and(v.schedule.clone()).map(|s| (v.on, s))
    }

    /// What kit `k` was last handed: its hits built, its sound and fader.
    #[cfg(test)]
    pub(crate) fn handed_kit(&self, k: usize) -> KitVoiced {
        lock(&self.sent).kits[k].clone()
    }

    // Values.

    /// Sets a patch or arrangement parameter by id. A drag is one undo step,
    /// "Set Cutoff". Brake and reverse are played: they reach the
    /// arrangement's bank and never the document. A patch section the patch
    /// lacks is made by the write, in the same step; a value the absent
    /// section already reads (its default, a generator off) makes nothing.
    pub fn set_param(&self, id: &str, value: f32) -> Result<(), String> {
        if om::PLAYED.contains(&id) {
            self.feeds.arrangement.set_by_id(id, value);
            return Ok(());
        }
        let track = self.selected_track();
        let found = self.read(|d| {
            let (home, key) = home(d.tree(), self.current(), track, id)?;
            let kind = match &home {
                Home::Node(n) => d.tree().get(*n)?.type_name().to_string(),
                Home::Section { kind, .. } => kind.clone(),
            };
            let spec = d.tree().registry().node_type(&kind)?.spec(&key)?.clone();
            Some((home, key, to_value(&spec, value)?))
        });
        let Some((home, key, want)) = found else {
            // An effect no node plays: a knob still mapped to it moves
            // nothing, as it did when only the bank heard it.
            let row = id.strip_prefix(om::TRACK_PREFIX).unwrap_or(id);
            if fx::parse_row(row).is_some() {
                return Ok(());
            }
            return Err(format!("unknown parameter: {id}"));
        };
        if home.reads_already(&key, &want) {
            return Ok(());
        }
        let label = format!("Set {}", title_case(name_of(id)));
        // Every track's ids read the same, so a drag's one step is named by
        // the node it lands on.
        let step = match &home {
            Home::Node(n) if id.starts_with(om::TRACK_PREFIX) => format!("param:{n:?}:{id}"),
            _ => format!("param:{id}"),
        };
        self.edit(&label, Some(&step), |tx| {
            let node = home.node(tx)?;
            tx.put(node, &key, want)
        })?;
        Ok(())
    }

    // Generators.

    /// The generators the current patch holds, in table order.
    pub fn generators(&self) -> Vec<&'static str> {
        lock(&self.sent).plan.generators.clone()
    }

    fn generator_kind(generator: &str) -> Result<&'static str, String> {
        GENERATORS
            .iter()
            .find(|g| **g == generator)
            .copied()
            .ok_or_else(|| format!("there is no generator called {generator}"))
    }

    /// Adds a generator to the current patch, switched on: one undo step,
    /// "Add Granular". One that reads a material reads the built-in drone.
    /// False, and no step, when the patch already has it.
    pub fn add_generator(&self, generator: &str) -> Result<bool, String> {
        let kind = Self::generator_kind(generator)?;
        let patch = self.owner("patch")?;
        let on = format!("{kind}.on");
        let (_, changed) = self.edit(&format!("Add {}", generator_label(kind)), None, |tx| {
            if tx.at(patch).and_then(|p| p.child(kind)).is_some() {
                return Ok(());
            }
            let node = tx.section(patch, kind)?;
            tx.put(node, &on, Value::Bool(true))
        })?;
        Ok(changed)
    }

    /// Takes a generator out of the current patch: its node goes, one undo
    /// step, "Remove Granular", and undo brings it back with its settings.
    /// Switching it off is `set_param`'s, and keeps it.
    pub fn remove_generator(&self, generator: &str) -> Result<bool, String> {
        let kind = Self::generator_kind(generator)?;
        let patch = self.owner("patch")?;
        let (_, changed) =
            self.edit(
                &format!("Remove {}", generator_label(kind)),
                None,
                |tx| match tx.at(patch).and_then(|p| p.child(kind)).map(|n| n.id()) {
                    Some(node) => tx.remove(node),
                    None => Ok(()),
                },
            )?;
        Ok(changed)
    }

    /// Every patch value back to its default and the chain emptied, as one
    /// step. The sound only: materials and their wiring, the tracker, the
    /// arrangement, the LFOs and the controller map are left alone. False when
    /// there was nothing to reset.
    pub fn reset_sound(&self) -> Result<bool, String> {
        let patch = self.owner("patch")?;
        let (_, changed) = self.edit("Reset Sound", None, |tx| {
            let mut writes = Vec::new();
            let mut effects = Vec::new();
            if let Some(p) = tx.at(patch) {
                for n in std::iter::once(p).chain(p.children()) {
                    if om::is_effect_node(&n) {
                        effects.push(n.id());
                        continue;
                    }
                    for (key, _) in n.stored_values() {
                        if PARAMS.iter().any(|d| d.id == key) {
                            writes.push((n.id(), key.to_string()));
                        }
                    }
                }
            }
            for (node, key) in writes {
                tx.reset(node, key.as_str())?;
            }
            for e in effects {
                tx.remove(e)?;
            }
            Ok(())
        })?;
        Ok(changed)
    }

    // The chain.

    /// The node a level's chain is on: `patch`, `arrangement`, or `track`,
    /// the selected one.
    fn owner(&self, layer: &str) -> Result<NodeId, String> {
        let track = self.selected_track();
        if layer == "track" && track.is_none() {
            return Err("no track is selected".into());
        }
        self.read(|d| match layer {
            "track" => om::tracks(d.tree()).get(track?).map(|t| t.id()),
            "patch" => patch_node(d.tree(), self.current()).map(|n| n.id()),
            "arrangement" => arrangement_node(d.tree()).map(|n| n.id()),
            _ => None,
        })
        .ok_or_else(|| format!("there is no level called {layer}"))
    }

    fn effect_at(&self, layer: &str, n: usize) -> Result<NodeId, String> {
        let owner = self.owner(layer)?;
        self.read(|d| {
            let chain = d.tree().get(owner)?.order(om::CHAIN);
            chain
                .into_iter()
                .find(|e| instance_of(d.tree(), e.id()) == Some(n))
                .map(|e| e.id())
        })
        .ok_or_else(|| "that effect is not in the chain".to_string())
    }

    /// An effect at the end of a level's chain, switched on. Answers the pool
    /// instance it plays.
    pub fn fx_add(&self, layer: &str, kind: &str) -> Result<usize, String> {
        let kind =
            Fx::from_name(kind).ok_or_else(|| format!("there is no effect called {kind}"))?;
        let owner = self.owner(layer)?;
        let (node, _) = self.edit(&format!("Add {}", title_case(kind.label())), None, |tx| {
            tx.add_effect(owner, kind)
        })?;
        self.read(|d| instance_of(d.tree(), node))
            .ok_or_else(|| "the effect did not land in the chain".to_string())
    }

    /// Takes an effect out of a level's chain. Undo brings it back with its
    /// settings.
    pub fn fx_remove(&self, layer: &str, n: usize) -> Result<(), String> {
        let node = self.effect_at(layer, n)?;
        let label = fx::POOL
            .get(n)
            .map_or_else(|| "Effect".into(), |(k, _)| title_case(k.label()));
        self.edit(&format!("Remove {label}"), None, |tx| tx.remove(node))?;
        Ok(())
    }

    /// Moves an effect one place earlier (`by` below zero) or later. Answers
    /// the instance it plays afterwards, which changes when it passes another
    /// of its kind (the k-th of a kind plays copy k), or None at an end.
    pub fn fx_move(&self, layer: &str, n: usize, by: i32) -> Result<Option<usize>, String> {
        let owner = self.owner(layer)?;
        let node = self.effect_at(layer, n)?;
        let mut order: Vec<NodeId> = self.read(|d| {
            d.tree()
                .get(owner)
                .map(|o| o.order(om::CHAIN).iter().map(|e| e.id()).collect())
                .unwrap_or_default()
        });
        let Some(at) = order.iter().position(|e| *e == node) else {
            return Ok(None);
        };
        let to = at as i64 + i64::from(by.signum());
        if to < 0 || to as usize >= order.len() || by == 0 {
            return Ok(None);
        }
        order.swap(at, to as usize);
        let label = fx::POOL
            .get(n)
            .map_or_else(|| "Effect".into(), |(k, _)| title_case(k.label()));
        let (_, changed) = self.edit(&format!("Move {label}"), None, |tx| {
            tx.set_order(owner, om::CHAIN, order)
        })?;
        if !changed {
            return Ok(None);
        }
        Ok(self.read(|d| instance_of(d.tree(), node)))
    }

    // History.

    pub fn undo(&self) -> Result<Option<String>, String> {
        let mut doc = lock(&self.doc);
        let commit = doc.undo().map_err(err)?;
        if commit.is_some() {
            self.sync(&doc, false);
        }
        drop(doc);
        if commit.is_some() {
            self.changed();
        }
        Ok(commit.map(|c| bare(&c.label, "Undo ")))
    }

    pub fn redo(&self) -> Result<Option<String>, String> {
        let mut doc = lock(&self.doc);
        let commit = doc.redo().map_err(err)?;
        if commit.is_some() {
            self.sync(&doc, false);
        }
        drop(doc);
        if commit.is_some() {
            self.changed();
        }
        Ok(commit.map(|c| bare(&c.label, "Redo ")))
    }

    /// Every step Undo can take, oldest first, and every step Redo can,
    /// next first. For the Edit menu and a history list.
    pub fn history_labels(&self) -> (Vec<String>, Vec<String>) {
        self.read(|d| {
            let tree = d.tree();
            (
                tree.undo_labels().map(str::to_string).collect(),
                tree.redo_labels().map(str::to_string).collect(),
            )
        })
    }

    /// What Undo and Redo would do, by name.
    pub fn history(&self) -> (Option<String>, Option<String>) {
        self.read(|d| {
            (
                d.tree().undo_label().map(str::to_string),
                d.tree().redo_label().map(str::to_string),
            )
        })
    }

    // The tracker.

    /// The tempo, swing and every track, with the patch each plays.
    pub fn tracker(&self) -> Tracker {
        lock(&self.sent).plan.tracker.clone()
    }

    /// How many tracks there are, of both kinds.
    pub fn track_count(&self) -> usize {
        lock(&self.sent).plan.tracker.tracks.len()
    }

    /// Where each track plays, in order: its voice or kit.
    pub fn slots(&self) -> Vec<Slot> {
        lock(&self.sent).plan.tracker.slots()
    }

    /// Each track's step light (`Track::light`), from the engine's count of
    /// each slot: the steps into the song, from 1, or 0 when it isn't running.
    pub fn step_lights(&self, heard: impl Fn(Slot) -> u32) -> Vec<i32> {
        let sent = lock(&self.sent);
        let tracker = &sent.plan.tracker;
        let in_song = matches!(sent.play_mode, PlayMode::Timeline(_));
        tracker
            .slots()
            .into_iter()
            .zip(&tracker.tracks)
            .map(|(slot, t)| match heard(slot) {
                0 => -1,
                n => t.light(n - 1, in_song),
            })
            .collect()
    }

    /// Shows the page of the selected clip's pattern that holds step `first`.
    /// Like the selection, not an edit and never saved. Nothing with no clip
    /// selected.
    pub fn show_page(&self, first: u32) -> Tracker {
        let doc = lock(&self.doc);
        {
            let mut sent = lock(&self.sent);
            let pattern = sent
                .selected_clip
                .and_then(|c| doc.tree().get(c))
                .and_then(|c| c.resolve(om::CLIP_PATTERN))
                .map(|p| p.id());
            sent.page = pattern.map(|p| (p, first));
        }
        self.sync(&doc, false);
        lock(&self.sent).plan.tracker.clone()
    }

    // The timeline.

    /// The loop region, and every track's patterns and clips.
    pub fn timeline(&self) -> Timeline {
        let doc = lock(&self.doc);
        let sent = lock(&self.sent);
        let plan = &sent.plan;
        let ticks = |step: u64| step as u32 * TICKS_PER_STEP;
        let (from, to) = plan
            .region
            .map_or((0, om::BAR_TICKS), |(a, b)| (ticks(a), ticks(b)));
        let tracks = om::tracks(doc.tree())
            .into_iter()
            .enumerate()
            .map(|(i, t)| (i, t, sent.mix.get(&t.id()).is_some_and(|m| m.preview)))
            .map(|(i, t, preview)| TimelineTrack {
                preview,
                patterns: om::notes::patterns_of(t)
                    .into_iter()
                    .filter_map(|p| {
                        Some(TimelinePattern {
                            rev: preview
                                .then(|| pattern_notes_at(plan, i, |q| q.node == Some(p.id())))
                                .flatten()
                                .map_or(0, |n| n.revision()),
                            id: plan.id_of(p.id())?,
                            label: match p.value(om::PATTERN_LABEL) {
                                Some(Value::Text(s)) => s,
                                _ => String::new(),
                            },
                            length: om::notes::pattern_ticks(p),
                        })
                    })
                    .collect(),
                clips: om::notes::clips_of(t)
                    .into_iter()
                    .filter_map(|c| {
                        Some(TimelineClip {
                            id: plan.id_of(c.node)?,
                            pattern: c.pattern.and_then(|p| plan.id_of(p)),
                            start: c.start,
                            length: c.length,
                            offset: c.offset,
                        })
                    })
                    .collect(),
            })
            .collect();
        Timeline {
            loop_start: from,
            loop_end: to,
            selected: sent.selected_clip.and_then(|c| plan.id_of(c)),
            tracks,
        }
    }

    /// What the clips of pattern `id` draw.
    pub fn pattern_notes(&self, id: u64) -> Result<PatternNotes, String> {
        let sent = lock(&self.sent);
        (0..sent.plan.tracker.tracks.len())
            .find_map(|i| pattern_notes_at(&sent.plan, i, |p| p.id == Some(id)))
            .ok_or_else(|| format!("there is no pattern {id}"))
    }

    /// Melody pattern `id` as the roll draws it.
    pub fn roll_notes(&self, id: u64) -> Result<RollNotes, String> {
        let sent = lock(&self.sent);
        let pattern = sent
            .plan
            .tracker
            .tracks
            .iter()
            .filter(|t| t.drums.is_none())
            .flat_map(|t| t.song.iter().flat_map(|s| &s.patterns))
            .find(|p| p.id == Some(id))
            .ok_or_else(|| format!("there is no melody pattern {id}"))?;
        let notes = pattern
            .notes
            .iter()
            .filter(|n| n.on && n.lane.is_none() && n.start < pattern.length)
            .filter_map(|n| {
                Some(RollNote {
                    id: sent.plan.id_of(n.node?)?,
                    start: n.start,
                    length: n.length,
                    pitch: n.pitch,
                    velocity: n.velocity,
                })
            })
            .collect();
        Ok(RollNotes {
            length: pattern.length,
            notes,
        })
    }

    /// Makes one edit to one note of melody pattern `id`: one undo step, and
    /// none when it changes nothing. A pattern or a note that has gone is
    /// refused. Answers the id of the note added, moved or stretched.
    pub fn edit_notes(&self, id: u64, edit: &NoteEdit) -> Result<Option<u64>, String> {
        let gone = || format!("there is no melody pattern {id}");
        let (pattern, found) = self.read(|d| {
            let node_of = |id| d.projection().node_of(id);
            let pattern = node_of(id)
                .and_then(|n| d.tree().get(n))
                .filter(|n| n.type_name() == om::PATTERN)
                .filter(|n| n.parent().is_some_and(|t| t.type_name() != om::DRUMS))
                .ok_or_else(gone)?;
            let found = edit.try_map(|note| {
                node_of(note).ok_or_else(|| "that note is no longer in the pattern".to_string())
            })?;
            Ok::<_, String>((pattern.id(), found))
        })?;
        let (node, _) = self.edit(found.label(), None, |tx| {
            let Some(at) = tx.at(pattern) else {
                return Ok(Err(gone()));
            };
            let length = om::notes::pattern_ticks(at);
            let before = om::notes::read_notes(at, &[]);
            let mut after = before.clone();
            let made = notes::edit_note(&mut after, length, &found, |n, node| n.node == Some(node));
            Ok(match made {
                Ok(made) => {
                    let nodes = tx.change_notes(pattern, &before, &after)?;
                    Ok(made.map(|i| nodes[i]))
                }
                Err(refused) => Err(refused),
            })
        })?;
        Ok(node?.and_then(|n| lock(&self.sent).plan.id_of(n)))
    }

    /// Sets whether track `track`'s clips draw their notes. Like mute, saved
    /// with the session and not an edit: no undo step, no unsaved mark.
    pub fn set_preview(&self, track: usize, on: bool) -> Result<(), String> {
        let mut sent = lock(&self.sent);
        let node = *sent
            .tracks
            .get(track)
            .ok_or_else(|| format!("there is no track {}", track + 1))?;
        sent.mix.entry(node).or_default().preview = on;
        Ok(())
    }

    /// Makes one edit to the clips, patterns or loop region: one undo step,
    /// and none when it changes nothing. A clip it makes or moves is selected.
    /// Answers whether the current patch changed with that, which the webview
    /// reads everything again for.
    pub fn edit_clips(&self, edit: &ClipEdit) -> Result<bool, String> {
        let arr = self.owner("arrangement")?;
        let found = self.read(|d| {
            edit.try_map(|named, id| {
                let (kind, what) = match named {
                    Named::Clip => (om::CLIP, "clip"),
                    Named::Pattern => (om::PATTERN, "pattern"),
                };
                d.projection()
                    .node_of(id)
                    .filter(|n| d.tree().get(*n).is_some_and(|n| n.type_name() == kind))
                    .ok_or_else(|| format!("there is no {what} {id}"))
            })
        })?;
        let (applied, _) = self.edit(found.label(), None, |tx| clips::apply(tx, arr, &found))?;
        match applied? {
            Some(clip) => self.select_clip_node(clip),
            None => Ok(false),
        }
    }

    /// Selects a clip, and its track, whose steps then show the clip's
    /// pattern; none, the track shows its first clip's again. Not an edit.
    /// Answers as `select_track` does.
    pub fn select_clip(&self, id: Option<u64>) -> Result<bool, String> {
        let Some(id) = id else {
            let doc = lock(&self.doc);
            lock(&self.sent).selected_clip = None;
            self.sync(&doc, false);
            return Ok(false);
        };
        let node = self
            .read(|d| {
                d.projection()
                    .node_of(id)
                    .filter(|n| d.tree().get(*n).is_some_and(|n| n.type_name() == om::CLIP))
            })
            .ok_or_else(|| format!("there is no clip {id}"))?;
        self.select_clip_node(node)
    }

    fn select_clip_node(&self, clip: NodeId) -> Result<bool, String> {
        let track = self
            .read(|d| {
                let on = d.tree().get(clip)?.parent()?.id();
                om::tracks(d.tree()).iter().position(|t| t.id() == on)
            })
            .ok_or("that clip is on no track")?;
        lock(&self.sent).selected_clip = Some(clip);
        self.select_track(track)
    }

    /// Takes the tempo, swing and each track's steps or grid, length, fader,
    /// kit and sidechain settings from `next`, matching tracks by place, as
    /// one step. Never adds or removes a track, and never changes what one
    /// plays or who ducks it. A drag on one track's fader is "Set Gain", on
    /// its Depth or Release "Set Depth" or "Set Release", its Key only
    /// switch "Set Key Only", and on a drums track's Tune or Decay "Set
    /// Tune" or "Set Decay", its switch "Set Drums"; anything else "Edit
    /// Steps", coalesced per track and pattern, so edits to two tracks or two
    /// patterns are two steps.
    ///
    /// Steps and hits sent for a pattern the track no longer shows (another
    /// clip was picked while they were on their way) are dropped, with the
    /// length: they change neither pattern. The rest of the track is taken.
    /// A track sent with no pattern id means the one shown.
    pub fn set_tracker(&self, next: Tracker) -> Result<Tracker, String> {
        let mut next = next.sanitised();
        let now = self.tracker();
        // A lane's name and what it plays are read only here: only its hits
        // are written, so stale ones sent back count for nothing.
        for (a, b) in now.tracks.iter().zip(&mut next.tracks) {
            let (Some(x), Some(y)) = (&a.drums, &mut b.drums) else {
                continue;
            };
            for (was, lane) in x.lanes.iter().zip(&mut y.lanes) {
                lane.label.clone_from(&was.label);
                lane.kind.clone_from(&was.kind);
                lane.material = was.material;
            }
        }
        // The webview sends steps and hits, never notes: each track holds the
        // notes it has, and `write_track` merges the steps and hits changed
        // into them, so a note no step or hit was edited on is never touched.
        // A writer that sends notes of its own (a sketch) is the exception:
        // those are the track's, and its steps and hits show them.
        for (a, b) in now.tracks.iter().zip(&mut next.tracks) {
            if a.is_drums() != b.is_drums() {
                continue;
            }
            let other = b.pattern.is_some() && b.pattern != a.pattern;
            if other {
                b.length = a.length;
                b.notes.clear();
            }
            // Steps of another page say nothing about this one; the length
            // sent with them still stands.
            if other || b.first != a.first {
                b.steps.clone_from(&a.steps);
                if let (Some(x), Some(y)) = (&a.drums, &mut b.drums) {
                    for (was, lane) in x.lanes.iter().zip(&mut y.lanes) {
                        lane.hits.clone_from(&was.hits);
                    }
                }
            }
            b.first = a.first;
            b.pattern = a.pattern;
            b.shown = a.shown;
            if b.notes.is_empty() {
                b.notes.clone_from(&a.notes);
            }
        }
        // What a track plays is never this call's: a stale `patch` sent back
        // counts for nothing.
        // Nor who ducks it, which is `set_track_duck`'s.
        let differs = |a: &Track, b: &Track| {
            // A pattern can be a length the steps aren't set to, 3 bars say.
            let length = tracker::snap_length(a.length);
            (length, &a.steps, a.gain, &a.drums, a.duck.settings())
                != (b.length, &b.steps, b.gain, &b.drums, b.duck.settings())
        };
        let changed: Vec<usize> = now
            .tracks
            .iter()
            .zip(&next.tracks)
            .enumerate()
            .filter(|(_, (a, b))| differs(a, b))
            .map(|(i, _)| i)
            .collect();
        let shared = (now.tempo, now.swing) != (next.tempo, next.swing);
        let (label, key) = match changed.as_slice() {
            [i] if !shared => {
                let (a, b) = (&now.tracks[*i], &next.tracks[*i]);
                match one_setting(a, b) {
                    Some((label, field)) => (label, format!("{field}:{i}")),
                    None => (
                        "Edit Steps",
                        format!("tracker:{i}:{}", a.pattern.unwrap_or(0)),
                    ),
                }
            }
            _ => (
                "Edit Steps",
                changed.iter().fold("tracker".to_string(), |key, &i| {
                    format!("{key}:{}", now.tracks[i].pattern.unwrap_or(0))
                }),
            ),
        };
        // A switch is a click, not a drag: each one its own step.
        let coalesce = (label != "Set Key Only").then_some(key.as_str());
        self.write_tracker(label, coalesce, next)
    }

    /// A whole-pattern edit on track `track`, one step; none when it changes
    /// nothing.
    pub fn edit_tracker(&self, track: usize, op: &tracker::Edit) -> Result<Tracker, String> {
        let next = self.tracker().apply(track, op);
        self.write_tracker(Tracker::label_of(op), None, next)
    }

    fn write_tracker(
        &self,
        label: &str,
        coalesce: Option<&str>,
        next: Tracker,
    ) -> Result<Tracker, String> {
        let next = next.sanitised();
        let arr = self.owner("arrangement")?;
        self.edit(label, coalesce, |tx| tx.write_tracker(arr, &next))?;
        Ok(self.tracker())
    }

    /// Add Track › Melody: a melody track at the end, sixteen empty steps at
    /// unity, playing the current patch, one undo step, "Add Track". Add
    /// Track › Drums (`drums`): a drums track at the end, switched on with an
    /// empty grid, "Add Drums". Each refused once its pool is full. Answers
    /// its place.
    pub fn add_track(&self, drums: bool) -> Result<usize, String> {
        let now = self.tracker();
        let tracks = now.tracks.len();
        if drums && now.drums().count() >= KITS {
            return Err(format!("a session plays at most {KITS} drums tracks"));
        }
        if !drums && now.melody().count() >= VOICES {
            return Err(format!("a session plays at most {VOICES} melody tracks"));
        }
        let arr = self.owner("arrangement")?;
        if drums {
            self.edit("Add Drums", None, |tx| {
                tx.add_track(arr, &Track::blank_drums()).map(|_| ())
            })?;
            return Ok(tracks);
        }
        let patch = self.read(|d| patch_node(d.tree(), self.current()).map(|p| p.id()));
        self.edit("Add Track", None, |tx| {
            let track = tx.add_track(arr, &Track::blank())?;
            match patch {
                Some(p) => tx.set_ref(track, om::TRACK_PATCH, Ref::here(p)),
                None => Ok(()),
            }
        })?;
        Ok(tracks)
    }

    /// Remove Track: track `track` with its steps or grid, one undo step
    /// named for it, "Remove Track 2" or "Remove Drums 1". Undo brings it
    /// back in its place. The tracks of its kind after it move down a voice
    /// or kit. Refused for the last melody track, which the current patch
    /// falls back on.
    pub fn remove_track(&self, track: usize) -> Result<(), String> {
        let node = self
            .read(|d| om::tracks(d.tree()).get(track).map(|t| t.id()))
            .ok_or_else(|| format!("there is no track {}", track + 1))?;
        let now = self.tracker();
        let slot = now.slots()[track];
        if matches!(slot, Slot::Melody(_)) && now.melody().count() <= 1 {
            return Err("a session keeps at least one melody track".into());
        }
        {
            let mut sent = lock(&self.sent);
            // The selection stays on the track it was on.
            sent.selected_track = sent
                .selected_track
                .map(|s| if s > track { s - 1 } else { s });
        }
        self.edit(&format!("Remove {}", track_name(slot)), None, |tx| {
            // The tracks it ducked are ducked no more, in the same step, so
            // a saved file never names a track that has gone and undo
            // brings the links back with it.
            let ducked: Vec<(NodeId, &'static str)> = tx
                .at(node)
                .map(|n| {
                    n.referrers()
                        .into_iter()
                        .filter(|(r, key)| om::is_track(r) && *key == om::duck_keys(r).by)
                        .map(|(r, _)| (r.id(), om::duck_keys(&r).by))
                        .collect()
                })
                .unwrap_or_default();
            for (r, key) in ducked {
                tx.clear_ref(r, key)?;
            }
            tx.remove(node)
        })?;
        Ok(())
    }

    /// The drums node of track `track` and its lane nodes, in the grid's
    /// order, or why there are none.
    fn lanes_of(&self, track: usize) -> Result<(NodeId, Vec<NodeId>), String> {
        self.read(|d| {
            let t = *om::tracks(d.tree())
                .get(track)
                .ok_or_else(|| format!("there is no track {}", track + 1))?;
            if t.type_name() != om::DRUMS {
                return Err("only a drums track has lanes".to_string());
            }
            Ok((t.id(), om::lanes(t).iter().map(|l| l.id()).collect()))
        })
    }

    /// A lane's name, for an undo step.
    fn lane_label(&self, lane: NodeId) -> String {
        self.read(|d| match d.tree().get(lane)?.value(om::LANE_LABEL) {
            Some(Value::Text(s)) => Some(s),
            _ => None,
        })
        .unwrap_or_default()
    }

    /// Add Lane: a lane at the end of drums track `track`'s grid, named from
    /// `tracker::ADD_LANE_NAMES` (the first not taken, then "Lane 5" and on), playing
    /// no sound until a material is assigned. One undo step, "Add Lane".
    /// Refused at `MAX_LANES`. Answers its place.
    pub fn add_lane(&self, track: usize) -> Result<usize, String> {
        let (drums, lanes) = self.lanes_of(track)?;
        if lanes.len() >= MAX_LANES {
            return Err(format!("a kit holds at most {MAX_LANES} lanes"));
        }
        let taken: Vec<String> = lanes.iter().map(|l| self.lane_label(*l)).collect();
        let label = tracker::ADD_LANE_NAMES
            .iter()
            .map(|n| (*n).to_string())
            .chain((lanes.len() + 1..).map(|n| format!("Lane {n}")))
            .find(|n| !taken.contains(n))
            .unwrap_or_default();
        self.edit("Add Lane", None, |tx| {
            tx.add_lane(drums, &label, LaneKind::Material).map(|_| ())
        })?;
        Ok(lanes.len())
    }

    /// Remove Lane: lane `lane` of drums track `track` with its hits, one
    /// undo step named for it, "Remove Kick". Undo brings it back in its
    /// place and slot. Its slot is emptied once the kit is quiet
    /// (`crate::hand_over`), so it rings out.
    pub fn remove_lane(&self, track: usize, lane: usize) -> Result<(), String> {
        let (_, lanes) = self.lanes_of(track)?;
        let node = *lanes
            .get(lane)
            .ok_or_else(|| format!("there is no lane {}", lane + 1))?;
        let label = self.lane_label(node);
        self.edit(&format!("Remove {label}"), None, |tx| {
            // The hits that name the lane, in every pattern, go with it in
            // the same step.
            let hits: Vec<NodeId> = tx
                .at(node)
                .and_then(|l| l.parent())
                .map(om::notes::patterns_of)
                .unwrap_or_default()
                .into_iter()
                .flat_map(|p| p.children().collect::<Vec<_>>())
                .filter(|n| {
                    n.type_name() == om::NOTE
                        && n.resolve(om::NOTE_LANE).map(|l| l.id()) == Some(node)
                })
                .map(|n| n.id())
                .collect();
            for hit in hits {
                tx.remove(hit)?;
            }
            tx.remove(node)
        })?;
        Ok(())
    }

    /// Rename Lane: lane `lane`'s name, one undo step, "Rename Lane", and
    /// none when the name is unchanged. Answers whether anything changed.
    pub fn rename_lane(&self, track: usize, lane: usize, name: &str) -> Result<bool, String> {
        let (_, lanes) = self.lanes_of(track)?;
        let node = *lanes
            .get(lane)
            .ok_or_else(|| format!("there is no lane {}", lane + 1))?;
        let name = modulation::valid_name(name, "a lane")?;
        if name == self.lane_label(node) {
            return Ok(false);
        }
        let (_, changed) = self.edit("Rename Lane", None, |tx| {
            tx.set_value(node, om::LANE_LABEL, Value::Text(name))
        })?;
        Ok(changed)
    }

    /// Move Lane: lane `lane` one place earlier (`by` below zero) or later,
    /// one undo step named for it, "Move Kick". Its slot stays, so nothing
    /// is rebuilt. Answers its new place, or none at an end.
    pub fn move_lane(&self, track: usize, lane: usize, by: i32) -> Result<Option<usize>, String> {
        let (drums, mut order) = self.lanes_of(track)?;
        if lane >= order.len() {
            return Err(format!("there is no lane {}", lane + 1));
        }
        let to = lane as i64 + i64::from(by.signum());
        if by == 0 || to < 0 || to as usize >= order.len() {
            return Ok(None);
        }
        let label = self.lane_label(order[lane]);
        order.swap(lane, to as usize);
        self.edit(&format!("Move {label}"), None, |tx| {
            tx.set_order(drums, om::LANES, order)
        })?;
        Ok(Some(to as usize))
    }

    /// Sets which track ducks track `track` (its *Ducked by* picker, roadmap
    /// row 41): the track at place `key`, or none. One undo step, "Set
    /// Ducked by", and none when nothing changes. Stored as a reference to
    /// the key track's node, so it follows the key through a reorder. A
    /// track can't be ducked by itself. Answers whether anything changed.
    pub fn set_track_duck(&self, track: usize, key: Option<usize>) -> Result<bool, String> {
        if key == Some(track) {
            return Err("a track can't be ducked by itself".into());
        }
        let found = self.read(|d| {
            let tracks = om::tracks(d.tree());
            let t = tracks
                .get(track)
                .ok_or_else(|| format!("there is no track {}", track + 1))?;
            let k = match key {
                Some(k) => Some(
                    tracks
                        .get(k)
                        .map(|n| n.id())
                        .ok_or_else(|| format!("there is no track {}", k + 1))?,
                ),
                None => None,
            };
            let by = om::duck_keys(t).by;
            let now = t.resolve(by).map(|n| n.id());
            Ok::<_, String>((t.id(), by, k, now))
        })?;
        let (t, by, want, now) = found;
        if want == now {
            return Ok(false);
        }
        let (_, changed) = self.edit("Set Ducked By", None, |tx| match want {
            Some(k) => tx.set_ref(t, by, Ref::here(k)),
            None => tx.clear_ref(t, by),
        })?;
        Ok(changed)
    }

    /// Sets what lane `lane` of drums track `track` (both by place) plays:
    /// the drum `kind` names, or with `kind` `material` the material
    /// `material`, a reference to it. One undo step, "Set Plays", and none
    /// when nothing changes; a drum clears the reference. A material whose
    /// file can't be read is refused. Answers whether anything changed.
    pub fn set_lane_plays(
        &self,
        track: usize,
        lane: usize,
        kind: &str,
        material: Option<u64>,
    ) -> Result<bool, String> {
        let drum = tracker::lane_kind(kind).ok_or_else(|| format!("no lane plays {kind}"))?;
        let sample = match (drum, material) {
            (LaneKind::Material, Some(id)) => {
                let node = self.sample(id)?;
                let path = self.pool().get(id).and_then(|m| m.path.clone());
                self.decode(&path)?;
                Some(node)
            }
            (LaneKind::Material, None) => return Err("a material lane needs a material".into()),
            (_, None) => None,
            (_, Some(_)) => return Err(format!("a {kind} lane plays no material")),
        };
        let (node, now) = self.read(|d| {
            let tracks = om::tracks(d.tree());
            let t = tracks
                .get(track)
                .filter(|t| t.type_name() == om::DRUMS)
                .ok_or_else(|| format!("track {} is no drums track", track + 1))?;
            let l = *om::lanes(*t)
                .get(lane)
                .ok_or_else(|| format!("there is no lane {}", lane + 1))?;
            let now = (
                l.value(om::LANE_KIND),
                l.resolve(om::LANE_MATERIAL).map(|n| n.id()),
            );
            Ok::<_, String>((l.id(), now))
        })?;
        let want = Value::Choice(kind.into());
        if now == (Some(want.clone()), sample) {
            return Ok(false);
        }
        let (_, changed) = self.edit("Set Plays", None, |tx| {
            tx.put(node, om::LANE_KIND, want)?;
            match sample {
                Some(s) => tx.set_ref(node, om::LANE_MATERIAL, Ref::here(s)),
                None => tx.clear_ref(node, om::LANE_MATERIAL),
            }
        })?;
        Ok(changed)
    }

    /// What Play plays.
    pub fn play_mode(&self) -> PlayMode {
        lock(&self.sent).play_mode
    }

    /// Chooses what Play plays. Not an edit: no undo step, no unsaved mark,
    /// nothing in the document. The voices and kits are handed over at once;
    /// the engine's fades carry the change.
    pub fn set_play_mode(&self, mode: PlayMode) {
        let doc = lock(&self.doc);
        {
            let mut sent = lock(&self.sent);
            if sent.play_mode == mode {
                return;
            }
            sent.play_mode = mode;
        }
        // The engine hears the rule before the voices change under it.
        self.feeds
            .voices
            .alone
            .store(mode.alone().bits(), Ordering::Release);
        self.sync(&doc, false);
    }

    /// Moves the playhead to the bar `tick` is in. While playing, the
    /// transport goes there at the next bar line and Stop still goes back to
    /// where Play began; stopped, it is where Play begins. Not an edit.
    pub fn seek(&self, tick: u32, playing: bool) {
        let step = u64::from(tick / TICKS_PER_STEP);
        let step = step - step % BAR;
        if playing {
            self.feeds.voices.seek.store(step, Ordering::Relaxed);
            return;
        }
        let doc = lock(&self.doc);
        lock(&self.sent).playhead = step;
        self.sync(&doc, false);
    }

    /// The playhead, in ticks.
    pub fn playhead(&self) -> u64 {
        lock(&self.sent).playhead * u64::from(TICKS_PER_STEP)
    }

    /// Selects track `track` in the scene view: the current patch becomes the
    /// one it plays, and no patch is auditioned. Not an edit. Answers whether
    /// the current patch changed, which the webview reads everything again
    /// for.
    pub fn select_track(&self, track: usize) -> Result<bool, String> {
        let mut doc = lock(&self.doc);
        let tracks = om::tracks(doc.tree());
        let t = *tracks
            .get(track)
            .ok_or_else(|| format!("there is no track {}", track + 1))?;
        let Some(played) = om::played_by(doc.tree(), t).map(|p| p.id()) else {
            // A drums track plays no patch: the current patch stays, and
            // nothing is auditioned while it is selected.
            select_in(&mut lock(&self.sent), doc.tree(), track);
            self.sync(&doc, false);
            return Ok(false);
        };
        let moved = self.current() != Some(played);
        // A gesture on the patch being left ends with it.
        let ended = moved && self.end_gesture(&mut doc);
        {
            let mut sent = lock(&self.sent);
            select_in(&mut sent, doc.tree(), track);
            sent.plan.current = Some(played);
        }
        self.sync(&doc, false);
        drop(doc);
        if ended {
            self.changed();
        }
        Ok(moved)
    }

    // Mute and solo.

    /// Every track's mute and solo, in order, as pressed and as heard.
    pub fn mix(&self) -> Vec<MixState> {
        let sent = lock(&self.sent);
        sent.tracks
            .iter()
            .zip(&sent.slots)
            .map(|(t, slot)| {
                let m = sent.mix.get(t).copied().unwrap_or_default();
                let heard = self.feeds.voices.heard_mix(*slot);
                MixState {
                    mute: m.mute,
                    solo: m.solo,
                    heard_mute: heard.mute,
                    heard_solo: heard.solo,
                }
            })
            .collect()
    }

    /// Mutes or unmutes track `track`, from the next bar while playing. Not
    /// an edit: no undo step, no unsaved mark.
    pub fn set_mute(&self, track: usize, on: bool) -> Result<Vec<MixState>, String> {
        self.set_mix(track, |m| m.mute = on)
    }

    /// Solos or unsolos track `track`, the same way. Any soloed track
    /// silences the tracks that are not; a muted track stays muted.
    pub fn set_solo(&self, track: usize, on: bool) -> Result<Vec<MixState>, String> {
        self.set_mix(track, |m| m.solo = on)
    }

    /// Flips track `track`'s mute: what a click, a key and the menu send, so
    /// a press always undoes the one before, whatever the webview last read.
    pub fn toggle_mute(&self, track: usize) -> Result<Vec<MixState>, String> {
        self.set_mix(track, |m| m.mute = !m.mute)
    }

    /// Flips track `track`'s solo, the same way.
    pub fn toggle_solo(&self, track: usize) -> Result<Vec<MixState>, String> {
        self.set_mix(track, |m| m.solo = !m.solo)
    }

    fn set_mix(
        &self,
        track: usize,
        f: impl FnOnce(&mut TrackMix),
    ) -> Result<Vec<MixState>, String> {
        {
            let mut sent = lock(&self.sent);
            let node = *sent
                .tracks
                .get(track)
                .ok_or_else(|| format!("there is no track {}", track + 1))?;
            f(sent.mix.entry(node).or_default());
            self.hand_mix(&mut sent, false);
        }
        Ok(self.mix())
    }

    // Modulation.

    /// The patch's LFOs, envelopes and links, and what the engine refuses of
    /// them and of the global LFOs.
    pub fn modulation(&self) -> (Modulation, Vec<Refused>) {
        let sent = lock(&self.sent);
        (sent.plan.modulation.clone(), sent.plan.refused())
    }

    /// The selected track's links to the global LFOs, under `track.` ids.
    pub fn track_links(&self) -> Links {
        let sent = lock(&self.sent);
        let links = sent
            .selected_track
            .and_then(|t| sent.plan.track_links.get(t));
        links
            .into_iter()
            .flatten()
            .map(|(id, link)| (format!("{}{id}", om::TRACK_PREFIX), *link))
            .collect()
    }

    /// The global LFOs, in their order.
    pub fn globals(&self) -> Vec<modulation::LfoRecord> {
        lock(&self.sent).plan.globals.clone()
    }

    /// Whether modulator `node` is a global LFO.
    fn is_global(&self, node: NodeId) -> bool {
        self.read(|d| d.tree().get(node).is_some_and(|n| om::is_global(&n)))
    }

    fn modulator(&self, id: u64, kind: &str) -> Result<NodeId, String> {
        self.read(|d| {
            let node = d.projection().node_of(id)?;
            (d.tree().get(node)?.type_name() == kind).then_some(node)
        })
        .ok_or_else(|| {
            let what = if kind == om::LFO { "LFO" } else { "envelope" };
            format!("there is no {what} {id}")
        })
    }

    pub fn add_lfo(&self) -> Result<(), String> {
        let patch = self.owner("patch")?;
        self.edit("Add LFO", None, |tx| new_lfo(tx, patch).map(|_| ()))?;
        Ok(())
    }

    pub fn add_envelope(&self) -> Result<(), String> {
        let patch = self.owner("patch")?;
        self.edit("Add Envelope", None, |tx| {
            new_envelope(tx, patch).map(|_| ())
        })?;
        Ok(())
    }

    /// A global LFO, named "Global LFO n", at the end of the globals.
    pub fn add_global_lfo(&self) -> Result<(), String> {
        self.edit("Add Global LFO", None, |tx| new_global_lfo(tx).map(|_| ()))?;
        Ok(())
    }

    /// Removes an LFO, a patch's or a global one, and the links that followed
    /// it: a global's in every patch. Undo brings them all back.
    pub fn remove_lfo(&self, id: u64) -> Result<(), String> {
        let node = self.modulator(id, om::LFO)?;
        let label = if self.is_global(node) {
            "Remove Global LFO"
        } else {
            "Remove LFO"
        };
        self.edit(label, None, |tx| tx.remove(node))?;
        Ok(())
    }

    pub fn remove_envelope(&self, id: u64) -> Result<(), String> {
        let node = self.modulator(id, om::MOD_ENV)?;
        self.edit("Remove Envelope", None, |tx| tx.remove(node))?;
        Ok(())
    }

    pub fn set_lfo(&self, lfo: modulation::LfoRecord) -> Result<(), String> {
        let node = self.modulator(lfo.id, om::LFO)?;
        if shard_dsp::Shape::from_name(&lfo.shape).is_none() {
            return Err(format!("there is no LFO shape called “{}”", lfo.shape));
        }
        let rate = lfo.rate.clamp(
            shard_dsp::modulation::MIN_RATE_HZ,
            shard_dsp::modulation::MAX_RATE_HZ,
        );
        let name = modulation::valid_name(&lfo.name, "an LFO")?;
        let key = format!("lfo:{}", lfo.id);
        let label = if self.is_global(node) {
            "Change Global LFO"
        } else {
            "Change LFO"
        };
        self.edit(label, Some(&key), |tx| {
            tx.put(node, "lfo.label", Value::Text(name))?;
            tx.put(node, "lfo.rate", Value::Float(om::float(rate)))?;
            tx.put(node, "lfo.shape", Value::Choice(lfo.shape.clone()))?;
            tx.put(
                node,
                "lfo.phase",
                Value::Float(om::float(lfo.phase.clamp(0.0, 1.0))),
            )
        })?;
        Ok(())
    }

    /// Writes an envelope's name, mode and curve as one edit,
    /// checking the record first so a bad one is a reason and not a refusal
    /// from deep in the tree. Coalesced under `envelope:<id>` for input with no
    /// begin and end (a slider, an arrow-key nudge); a plain edit otherwise.
    pub fn set_envelope(
        &self,
        env: modulation::EnvelopeRecord,
        coalesce: bool,
    ) -> Result<(), String> {
        let node = self.modulator(env.id, om::MOD_ENV)?;
        let writes = envelope_writes(&env)?;
        let key = format!("envelope:{}", env.id);
        self.edit("Change Envelope", coalesce.then_some(key.as_str()), |tx| {
            write_envelope(tx, node, &writes)
        })?;
        Ok(())
    }

    /// Opens a gesture on an envelope: a drag of a curve point, a handle or a
    /// slider. Its applies are visible at once and cut one undo step at
    /// `envelope_gesture_end`.
    ///
    /// A gesture already open (a drag whose end never came) is ended first, so
    /// what it did is kept as its own step, rather than cancelled: the user
    /// saw those changes land.
    pub fn envelope_gesture_begin(&self, id: u64) -> Result<(), String> {
        self.modulator(id, om::MOD_ENV)?;
        let mut doc = lock(&self.doc);
        let mut slot = lock(&self.gesture);
        if let Some(old) = slot.take() {
            let _ = doc.end(old.id);
        }
        let g = doc.begin("Change Envelope").map_err(err)?;
        *slot = Some(Open {
            id: g,
            envelope: id,
        });
        Ok(())
    }

    /// Writes the envelope inside the open gesture, and hands the engine what
    /// changed. Nothing is cut into history until the gesture ends.
    pub fn envelope_gesture_apply(&self, env: modulation::EnvelopeRecord) -> Result<(), String> {
        let writes = envelope_writes(&env)?;
        let mut doc = lock(&self.doc);
        let g = self.open_gesture(env.id)?;
        let node = doc
            .projection()
            .node_of(env.id)
            .ok_or_else(|| format!("there is no envelope {}", env.id))?;
        let (_, commit) = doc
            .within(g, |tx| write_envelope(tx, node, &writes))
            .map_err(err)?;
        if commit.is_some() {
            self.sync(&doc, false);
        }
        drop(doc);
        if commit.is_some() {
            self.changed();
        }
        Ok(())
    }

    /// Closes the gesture and cuts its undo step, if it changed anything.
    /// Ending with none open is not an error: a release that follows a cancel.
    pub fn envelope_gesture_end(&self) -> Result<(), String> {
        let mut doc = lock(&self.doc);
        let Some(open) = lock(&self.gesture).take() else {
            return Ok(());
        };
        doc.end(open.id).map_err(err)?;
        drop(doc);
        // The step now exists, so the Undo title has changed.
        self.changed();
        Ok(())
    }

    /// Closes the gesture and puts the envelope back as it was when the
    /// gesture began, leaving no undo step. Edits made elsewhere while it was
    /// open (a knob) are put back with it, because rhizome restores the whole
    /// tree to the gesture's start.
    pub fn envelope_gesture_cancel(&self) -> Result<(), String> {
        let mut doc = lock(&self.doc);
        let Some(open) = lock(&self.gesture).take() else {
            return Ok(());
        };
        let commit = doc.cancel(open.id).map_err(err)?;
        if commit.is_some() {
            self.sync(&doc, false);
        }
        drop(doc);
        self.changed();
        Ok(())
    }

    /// The open gesture's id, if it is on envelope `envelope`.
    fn open_gesture(&self, envelope: u64) -> Result<GestureId, String> {
        match &*lock(&self.gesture) {
            Some(open) if open.envelope == envelope => Ok(open.id),
            Some(_) => Err("a gesture is open on another envelope".into()),
            None => Err("no envelope gesture is open".into()),
        }
    }

    /// The node and key a link onto parameter `id` lands on: the current
    /// patch's, or the selected track's for a `track.` id.
    fn link_home(&self, id: &str) -> Result<(Home, String), String> {
        if id.starts_with(arrangement::PREFIX) {
            return Err(format!(
                "{id} is the arrangement's and can't follow a modulator"
            ));
        }
        let track = self.selected_track();
        self.read(|d| home(d.tree(), self.current(), track, id))
            .ok_or_else(|| format!("there is no parameter called {id}"))
    }

    /// Parameter `id`, the current patch's or the selected track's, follows
    /// modulator `source`, from `lo` to `hi` of its range, replacing whatever
    /// it followed. A track's follows only a global LFO.
    pub fn link_param(&self, id: &str, source: u64, lo: f32, hi: f32) -> Result<(), String> {
        let (target, key) = self.link_home(id)?;
        let source = self
            .read(|d| d.projection().node_of(source))
            .ok_or_else(|| format!("there is no LFO or envelope {source} to link to"))?;
        let on_track = id.starts_with(om::TRACK_PREFIX);
        if on_track && !self.is_global(source) {
            let (patch, name) = self.read(|d| modulator_words(d.tree(), source));
            return Err(format!(
                "{name} belongs to {patch}, and a track's effects can follow only a global LFO"
            ));
        }
        // A drag's one step, named by the node as `set_param`'s is.
        let step = match &target {
            Home::Node(n) if on_track => format!("link:{n:?}:{id}"),
            _ => format!("link:{id}"),
        };
        self.edit("Link Parameter", Some(&step), |tx| {
            let target = target.node(tx)?;
            unlink(tx, target, &key)?;
            tx.link(target, &key, source, lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0))
        })?;
        Ok(())
    }

    /// Parameter `id` follows a new LFO (`kind` "lfo") or envelope
    /// ("envelope"), added to the current patch for it, or a new global LFO
    /// ("global-lfo"), the only one a track's can: one undo step, from the
    /// link menu.
    pub fn link_new(&self, id: &str, kind: &str, lo: f32, hi: f32) -> Result<(), String> {
        let (target, key) = self.link_home(id)?;
        type Add = fn(&mut Edit<'_>, NodeId) -> rhizome_core::Result<NodeId>;
        let (label, own): (_, Option<Add>) = match kind {
            "lfo" => ("Link to New LFO", Some(new_lfo)),
            "envelope" => ("Link to New Envelope", Some(new_envelope)),
            "global-lfo" => ("Link to New Global LFO", None),
            _ => return Err(format!("there is no kind of modulator called {kind}")),
        };
        if own.is_some() && id.starts_with(om::TRACK_PREFIX) {
            return Err(format!(
                "a new {kind} would belong to a patch, and a track's effects can follow only a global LFO"
            ));
        }
        let own = own
            .map(|add| Ok::<_, String>((add, self.owner("patch")?)))
            .transpose()?;
        self.edit(label, None, |tx| {
            let source = match own {
                Some((add, patch)) => add(tx, patch)?,
                None => new_global_lfo(tx)?,
            };
            let target = target.node(tx)?;
            unlink(tx, target, &key)?;
            tx.link(target, &key, source, lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0))
        })?;
        Ok(())
    }

    pub fn unlink_param(&self, id: &str) -> Result<(), String> {
        let track = self.selected_track();
        let Some((target, key)) = self.read(|d| locate(d.tree(), self.current(), track, id)) else {
            return Ok(());
        };
        self.edit("Unlink Parameter", None, |tx| unlink(tx, target, &key))?;
        Ok(())
    }

    // Presets.

    /// The node a preset names, such as `grain`, `amp`, `patch` or
    /// `fx.3.chorus`: patch only. A section the patch lacks is
    /// `Home::Section`, made by saving or applying a preset to it.
    fn preset_node(&self, node: &str) -> Result<Home, String> {
        self.read(|d| {
            let current = self.current();
            let patch = patch_node(d.tree(), current)?;
            if node == om::PATCH {
                return Some(Home::Node(patch.id()));
            }
            if node.starts_with("fx.") {
                return locate(d.tree(), current, None, &format!("{node}.on"))
                    .map(|(n, _)| Home::Node(n));
            }
            match patch.child(node) {
                Some(n) => Some(Home::Node(n.id())),
                None => om::PATCH_NODES.contains(&node).then(|| Home::Section {
                    patch: patch.id(),
                    kind: node.to_string(),
                }),
            }
        })
        .ok_or_else(|| format!("there is no {node} to keep presets for"))
    }

    /// Runs a preset verb on `home`'s node. A section the patch lacks is made
    /// first, under a gesture named `label`, so the making and the verb are
    /// one undo step.
    fn on_preset_node<T>(
        &self,
        home: &Home,
        label: &str,
        f: impl FnOnce(&mut Document<Shard>, NodeId) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut doc = lock(&self.doc);
        let out = match home {
            Home::Node(n) => f(&mut doc, *n),
            Home::Section { .. } => {
                self.end_gesture(&mut doc);
                let g = doc.begin(label).map_err(err)?;
                let out = doc
                    .within(g, |tx| home.node(tx))
                    .map_err(err)
                    .and_then(|(n, _)| f(&mut doc, n));
                if out.is_ok() {
                    doc.end(g).map_err(err)?;
                } else {
                    let _ = doc.cancel(g);
                }
                self.sync(&doc, false);
                out
            }
        };
        drop(doc);
        self.changed();
        out
    }

    pub fn preset_names(&self, node: &str) -> Vec<String> {
        let Ok(home) = self.preset_node(node) else {
            return Vec::new();
        };
        self.read(|d| {
            // Presets are kept per kind: a section the patch lacks offers
            // what another patch's of its kind does.
            let n = match &home {
                Home::Node(n) => Some(*n),
                Home::Section { kind, .. } => om::patches(d.tree())
                    .into_iter()
                    .find_map(|p| p.child(kind))
                    .map(|n| n.id()),
            };
            n.and_then(|n| d.preset_names(n).ok()).unwrap_or_default()
        })
        .into_iter()
        .filter_map(|p| match p {
            PresetRef::User(label) => Some(label),
            PresetRef::Catalogue(_) => None,
        })
        .collect()
    }

    pub fn save_preset(&self, node: &str, name: &str) -> Result<(), String> {
        let home = self.preset_node(node)?;
        self.on_preset_node(&home, "Save Preset", |doc, n| {
            doc.save_preset(n, name).map(|_| ()).map_err(err)
        })
    }

    pub fn update_preset(&self, node: &str, name: &str) -> Result<(), String> {
        let home = self.preset_node(node)?;
        self.on_preset_node(&home, "Update Preset", |doc, n| {
            doc.update_preset(n, name).map(|_| ()).map_err(err)
        })
    }

    /// Applies a preset: the node's values and links, never its switch.
    pub fn apply_preset(&self, node: &str, name: &str) -> Result<ApplyReport, String> {
        let home = self.preset_node(node)?;
        let report = self.on_preset_node(&home, "Apply Preset", |doc, n| {
            let (report, commit) = doc
                .apply_preset(n, &PresetRef::User(name.to_string()))
                .map_err(err)?;
            if commit.is_some() {
                self.sync(doc, false);
            }
            Ok(report)
        })?;
        let prefix = format!("{node}.");
        let refused = lock(&self.sent)
            .plan
            .mod_set()
            .1
            .into_iter()
            .filter(|r| r.id.starts_with(&prefix))
            .collect();
        let (other, unknown): (Vec<_>, Vec<_>) = report
            .skipped
            .into_iter()
            .partition(|s| s.ends_with(om::OTHER_PATCH_LINK));
        // By the row's name, as the note reads it: "Density", not
        // "grain.density". A palette effect's keys are its kind's own ids.
        let other_patch = other
            .into_iter()
            .map(|s| {
                let key = s.trim_end_matches(om::OTHER_PATCH_LINK);
                PARAMS
                    .iter()
                    .chain(Fx::ALL.iter().flat_map(|k| k.rows()))
                    .find(|p| p.id == key)
                    .map_or(key, |p| p.name)
                    .to_string()
            })
            .collect();
        Ok(ApplyReport {
            applied: report.applied,
            unknown,
            other_patch,
            refused,
        })
    }

    // Materials.

    pub fn pool(&self) -> Pool {
        lock(&self.sent).plan.pool.clone()
    }

    /// Whether a material's audio is in hand: decoded, or the drone.
    pub fn loaded(&self, id: u64) -> Option<Arc<Loaded>> {
        let pool = self.pool();
        let m = pool.get(id)?;
        lock(&self.decoded).get(&m.path).cloned()
    }

    /// Decodes a file into the cache, outside any document lock.
    fn decode(&self, path: &Option<String>) -> Result<(), String> {
        if lock(&self.decoded).contains_key(path) {
            return Ok(());
        }
        let Some(p) = path else { return Ok(()) };
        let loaded = Arc::new(source::load(p, self.sample_rate)?);
        lock(&self.decoded).insert(path.clone(), loaded);
        Ok(())
    }

    /// Adds a WAV, whole and at its own pitch. A generator with no material
    /// yet reads it, so the first file added is heard at once.
    pub fn add_material(&self, path: &str) -> Result<(), String> {
        let key = Some(path.to_string());
        self.decode(&key)?;
        let name = lock(&self.decoded)
            .get(&key)
            .map_or_else(|| path.to_string(), |l| l.name.clone());
        self.add_sample(&name, path)
    }

    /// Adds a finished take (epic 44) to the pool as one step, "Record Take".
    /// Unlike a file added by hand, nothing is wired to it: a take is
    /// material to load deliberately.
    pub fn add_take(&self, path: &str) -> Result<(), String> {
        let key = Some(path.to_string());
        self.decode(&key)?;
        let name = lock(&self.decoded)
            .get(&key)
            .map_or_else(|| path.to_string(), |l| l.name.clone());
        self.insert_sample(&name, path, "Record Take", false)
    }

    /// Adds the built-in drone back, after it was removed.
    pub fn add_drone(&self) -> Result<(), String> {
        self.add_sample(DRONE_NAME, "")
    }

    fn add_sample(&self, name: &str, path: &str) -> Result<(), String> {
        let label = if path.is_empty() {
            "Add Drone"
        } else {
            "Import"
        };
        self.insert_sample(name, path, label, true)
    }

    fn insert_sample(&self, name: &str, path: &str, label: &str, wire: bool) -> Result<(), String> {
        let patch = self.owner("patch")?;
        self.edit(label, None, |tx| {
            let mut pool = Pool::default();
            pool.materials.push(materials::MaterialRecord {
                id: 0,
                name: name.to_string(),
                path: (!path.is_empty()).then(|| path.to_string()),
                octave: 0.0,
                trim_start: 0.0,
                trim_end: 1.0,
                root: None,
                regions: Vec::new(),
            });
            let added = tx.add_pool(&pool)?;
            let Some(&(_, sample)) = added.first() else {
                return Ok(());
            };
            if !wire {
                return Ok(());
            }
            for g in om::READS_MATERIAL {
                let key = format!("{g}.source");
                let generator = tx
                    .at(patch)
                    .and_then(|p| p.child(g))
                    .filter(|n| n.resolve(&key).is_none())
                    .map(|n| n.id());
                if let Some(generator) = generator {
                    tx.set_ref(generator, key.as_str(), Ref::here(sample))?;
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    fn sample(&self, id: u64) -> Result<NodeId, String> {
        self.read(|d| {
            let node = d.projection().node_of(id)?;
            (d.tree().get(node)?.type_name() == om::SAMPLE).then_some(node)
        })
        .ok_or_else(|| format!("there is no material {id}"))
    }

    /// Removes a material. A generator that read it goes silent.
    pub fn remove_material(&self, id: u64) -> Result<(), String> {
        let node = self.sample(id)?;
        self.edit("Remove Material", None, |tx| tx.remove(node))?;
        Ok(())
    }

    /// Wires a material into `material` (Sample) or `grain` (Granular), or
    /// unwires it with none. A material whose file can't be read is refused.
    pub fn wire_material(&self, generator: &str, material: Option<u64>) -> Result<(), String> {
        if !om::READS_MATERIAL.contains(&generator) {
            return Err(format!("{generator} does not read a material"));
        }
        let sample = match material {
            Some(id) => {
                let node = self.sample(id)?;
                let path = self.pool().get(id).and_then(|m| m.path.clone());
                self.decode(&path)?;
                Some(node)
            }
            None => None,
        };
        let patch = self.owner("patch")?;
        let key = format!("{generator}.source");
        self.edit("Wire Material", None, |tx| {
            let g = tx
                .at(patch)
                .and_then(|p| p.child(generator))
                .map(|n| n.id());
            match (g, sample) {
                // Unwiring a generator the patch lacks changes nothing.
                (None, None) => Ok(()),
                (g, Some(s)) => {
                    let g = match g {
                        Some(g) => g,
                        None => tx.section(patch, generator)?,
                    };
                    tx.set_ref(g, key.as_str(), Ref::here(s))
                }
                (Some(g), None) => tx.clear_ref(g, key.as_str()),
            }
        })?;
        Ok(())
    }

    /// Sets a material's octave, trim and root note.
    pub fn set_material(
        &self,
        id: u64,
        octave: f32,
        trim_start: f32,
        trim_end: f32,
        root: Option<u8>,
    ) -> Result<(), String> {
        let node = self.sample(id)?;
        let range = f64::from(shard_dsp::sources::OCTAVE_RANGE);
        let octave = f64::from(octave).round().clamp(-range, range) as i64;
        let root = match root {
            Some(r) => serde_json::json!(r.min(127)),
            None => serde_json::Value::Null,
        };
        self.edit("Change Material", Some(&format!("material:{id}")), |tx| {
            tx.put(node, "sample.octave", Value::Int(octave))?;
            tx.put(
                node,
                "sample.start",
                Value::Float(om::float(trim_start.clamp(0.0, 1.0))),
            )?;
            tx.put(
                node,
                "sample.end",
                Value::Float(om::float(trim_end.clamp(0.0, 1.0))),
            )?;
            tx.put(node, "sample.root", Value::Shaped(root))
        })?;
        Ok(())
    }

    // Regions (roadmap row 49): stretches of a material marked while hunting
    // through it. They live on the material's node as `sample.regions`, so
    // they save with the document and each change is one undo step.

    /// A material's regions, in order.
    pub fn regions(&self, id: u64) -> Vec<materials::Region> {
        self.pool()
            .get(id)
            .map(|m| m.regions.clone())
            .unwrap_or_default()
    }

    fn write_regions(
        &self,
        id: u64,
        label: &str,
        coalesce: Option<&str>,
        regions: &[materials::Region],
    ) -> Result<(), String> {
        let node = self.sample(id)?;
        self.edit(label, coalesce, |tx| {
            tx.put(node, "sample.regions", om::regions_value(regions))
        })?;
        Ok(())
    }

    /// A region from two fractions in either order, clamped to the file.
    fn region_between(a: f32, b: f32) -> Result<materials::Region, String> {
        if !a.is_finite() || !b.is_finite() {
            return Err("that region has no place".into());
        }
        let (a, b) = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
        let region = materials::Region {
            start: a.min(b),
            end: a.max(b),
        };
        if region.end - region.start < MIN_REGION {
            return Err("that region is too short".into());
        }
        Ok(region)
    }

    /// Adds a region by hand, among the others in time order, and returns the
    /// index it took. One undo step, "Add Region".
    pub fn add_region(&self, id: u64, start: f32, end: f32) -> Result<usize, String> {
        let new = Self::region_between(start, end)?;
        let mut regions = self.regions(id);
        let at = regions
            .iter()
            .position(|r| r.start > new.start)
            .unwrap_or(regions.len());
        regions.insert(at, new);
        self.write_regions(id, "Add Region", None, &regions)?;
        Ok(at)
    }

    /// Removes region `index`. One undo step, "Remove Region".
    pub fn remove_region(&self, id: u64, index: usize) -> Result<(), String> {
        let mut regions = self.regions(id);
        if index >= regions.len() {
            return Err(format!("there is no region {}", index + 1));
        }
        regions.remove(index);
        self.write_regions(id, "Remove Region", None, &regions)
    }

    /// Moves or resizes region `index`. A drag is one undo step, "Move
    /// Region". The index is kept: a region dragged past another does not
    /// change places with it.
    pub fn set_region(&self, id: u64, index: usize, start: f32, end: f32) -> Result<(), String> {
        let new = Self::region_between(start, end)?;
        let mut regions = self.regions(id);
        let Some(slot) = regions.get_mut(index) else {
            return Err(format!("there is no region {}", index + 1));
        };
        *slot = new;
        self.write_regions(
            id,
            "Move Region",
            Some(&format!("region:{id}:{index}")),
            &regions,
        )
    }

    /// Replaces the material's regions with one from each detected transient
    /// to the next, or to where the sound dies away. `sensitivity` is
    /// `shard_dsp::onset`'s, 0 to 1. One undo step, "Detect Regions".
    /// Returns how many there are now.
    pub fn detect_regions(&self, id: u64, sensitivity: f32) -> Result<usize, String> {
        self.sample(id)?;
        let loaded = self
            .loaded(id)
            .ok_or_else(|| "that material's audio is not loaded".to_string())?;
        let samples = &loaded.samples;
        let rate = self.sample_rate;
        let onsets = shard_dsp::onset::detect_onsets(samples, rate, sensitivity);
        let len = samples.len().max(1) as f32;
        let regions: Vec<materials::Region> =
            shard_dsp::onset::regions_from_onsets(samples, rate, &onsets)
                .into_iter()
                .map(|(a, b)| materials::Region {
                    start: a as f32 / len,
                    end: b as f32 / len,
                })
                .filter(|r| r.end - r.start >= MIN_REGION)
                .collect();
        self.write_regions(id, "Detect Regions", None, &regions)?;
        Ok(regions.len())
    }

    /// Writes region `index` of a material to a new WAV in `dir` and adds it
    /// to the pool, wired to nothing, as one undo step, "Extract Region". Undo takes
    /// it out of the pool; the file stays. Returns the new file's path.
    pub fn extract_region_to(
        &self,
        dir: &Path,
        id: u64,
        index: usize,
        product: &str,
        date: &str,
    ) -> Result<String, String> {
        let record = self
            .pool()
            .get(id)
            .cloned()
            .ok_or_else(|| format!("there is no material {id}"))?;
        let source = record
            .path
            .ok_or("the built-in drone has no file to extract from")?;
        let region = record
            .regions
            .get(index)
            .copied()
            .ok_or_else(|| format!("there is no region {}", index + 1))?;
        let path =
            crate::extract::write_region(dir, &source, region.start, region.end, product, date)?;
        let key = Some(path.clone());
        let added = (|| {
            self.decode(&key)?;
            let name = lock(&self.decoded)
                .get(&key)
                .map_or_else(|| path.clone(), |l| l.name.clone());
            self.insert_sample(&name, &path, "Extract Region", false)
        })();
        if let Err(e) = added {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        Ok(path)
    }

    // The controller map a patch plays with.

    pub fn controller_map(&self) -> Option<MapRef> {
        self.read(
            |d| match patch_node(d.tree(), self.current())?.value("patch.map")? {
                Value::Shaped(j) => serde_json::from_value(j).ok(),
                _ => None,
            },
        )
    }

    /// Records the map the patch plays with. One step, as choosing a map is
    /// part of how the patch is played.
    pub fn set_controller_map(&self, map: Option<&MapRef>) -> Result<(), String> {
        let patch = self.owner("patch")?;
        let value = map.map_or(
            serde_json::Value::Null,
            |m| serde_json::json!({ "id": m.id, "name": m.name }),
        );
        self.edit("Choose Controller Map", None, |tx| {
            tx.put(patch, "patch.map", Value::Shaped(value))
        })?;
        Ok(())
    }

    // Patches.

    /// Every patch, in order, for the scene view.
    pub fn patches(&self) -> Vec<PatchInfo> {
        self.read(|d| {
            let tree = d.tree();
            let current = patch_node(tree, self.current()).map(|n| n.id());
            let played = played_patches(tree);
            let (auditioned, mode) = {
                let sent = lock(&self.sent);
                (sent.voices[AUDITION].patch, sent.play_mode)
            };
            let all = om::patches(tree);
            let several = all.len() > 1;
            all.iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let is_played = played.contains(&p.id());
                    Some(PatchInfo {
                        id: d.projection().id_of(p.id())?,
                        name: om::patch_name(p, i),
                        current: Some(p.id()) == current,
                        played: is_played,
                        auditioned: (mode.is_alone() || !is_played) && auditioned == Some(p.id()),
                        deletable: several && !is_played,
                    })
                })
                .collect()
        })
    }

    /// The current patch's runtime id, as `patches` lists it.
    pub fn current_patch(&self) -> Option<u64> {
        let sent = lock(&self.sent);
        sent.plan.current.and_then(|n| sent.plan.id_of(n))
    }

    /// New Patch: a patch at its defaults, "Patch N", holding only its
    /// material, which reads the drone, and an empty chain, at the end of the
    /// order. One undo step, and it becomes the current patch, selected, so
    /// it is auditioned.
    pub fn new_patch(&self) -> Result<u64, String> {
        let mut doc = lock(&self.doc);
        // A gesture on the patch being left ends first, as its own step.
        self.end_gesture(&mut doc);
        let (patch, commit) = doc.edit("New Patch", |tx| tx.new_patch()).map_err(err)?;
        self.make_current(patch);
        if commit.is_some() {
            self.sync(&doc, false);
        }
        let id = doc.projection().id_of(patch);
        drop(doc);
        self.changed();
        id.ok_or_else(|| "the new patch did not compile".to_string())
    }

    /// Renames a patch: its `patch.label`, trimmed. One undo step named for
    /// the name it had, "Rename Patch 2". An empty name, or the name it
    /// already shows, changes nothing and makes no step. Answers whether it
    /// changed.
    pub fn rename_patch(&self, id: u64, name: &str) -> Result<bool, String> {
        let (node, old) = self.read(|d| {
            let node = patch_of(d, id)?;
            Ok::<_, String>((node, display_name(d.tree(), node)))
        })?;
        if name.trim().is_empty() || name.trim() == old {
            return Ok(false);
        }
        let name = modulation::valid_name(name, "a patch")?;
        let (_, changed) = self.edit(&format!("Rename {old}"), None, |tx| {
            tx.set_value(node, om::PATCH_LABEL, Value::Text(name))
        })?;
        Ok(changed)
    }

    /// Renames track `track`: its `track.label` (or `drums.label`), trimmed.
    /// One undo step, "Rename Track". An empty name, or the track's place
    /// ("Track 2"), clears the label so the track shows its place again. A
    /// name that is already another track's name or place is refused, since
    /// the agent addresses tracks by either. A name it already shows changes
    /// nothing and makes no step. Answers whether it changed.
    pub fn rename_track(&self, track: usize, name: &str) -> Result<bool, String> {
        let now = self.tracker();
        let node = self.read(|d| om::tracks(d.tree()).get(track).map(|n| n.id()));
        let (Some(node), Some(old)) = (node, now.tracks.get(track).map(|t| t.label.clone())) else {
            return Err(format!("there is no track {}", track + 1));
        };
        let name = name.trim();
        let place = now.place_names().swap_remove(track);
        let want = if name.is_empty() || name.eq_ignore_ascii_case(&place) {
            String::new()
        } else {
            let name = modulation::valid_name(name, "a track")?;
            if let Some(why) = now.label_refusal(Some(track), &name) {
                return Err(why);
            }
            name
        };
        if want == old {
            return Ok(false);
        }
        let (_, changed) = self.edit("Rename Track", None, |tx| tx.set_track_label(node, &want))?;
        Ok(changed)
    }

    /// Deletes a patch and everything in it: its chain, modulators and links.
    /// One undo step, "Delete Patch 2", and undo brings it back as it was, in
    /// its place. Refused for the last patch and for one a track plays.
    /// When it was current, the first track's patch becomes current. Answers
    /// whether the current patch changed.
    pub fn delete_patch(&self, id: u64) -> Result<bool, String> {
        let mut doc = lock(&self.doc);
        let node = patch_of(&doc, id)?;
        let name = display_name(doc.tree(), node);
        if om::patches(doc.tree()).len() <= 1 {
            return Err(format!("{name} is the only patch, so it can't be deleted"));
        }
        if played_patches(doc.tree()).contains(&node) {
            return Err(format!(
                "a track plays {name}; pick another patch for it to play first"
            ));
        }
        let was_current = patch_node(doc.tree(), self.current()).map(|n| n.id()) == Some(node);
        // A gesture on the patch going ends first, as its own step.
        let ended = was_current && self.end_gesture(&mut doc);
        let (_, commit) = doc
            .edit(&format!("Delete {name}"), |tx| tx.remove(node))
            .map_err(err)?;
        if commit.is_some() {
            // The current patch has gone, so `sync` falls back to the first
            // track's.
            self.sync(&doc, false);
        }
        drop(doc);
        if commit.is_some() || ended {
            self.changed();
        }
        Ok(was_current && commit.is_some())
    }

    /// Duplicates a patch: a deep copy straight after it in the order, named
    /// "Patch 2 copy", with its chain, modulators, links (onto the copy's own
    /// modulators), materials' wiring and controller map. One undo step,
    /// "Duplicate Patch 2", and the copy becomes current and selected. Presets are kept
    /// per kind, not per patch, so the copy offers the same ones.
    pub fn duplicate_patch(&self, id: u64) -> Result<u64, String> {
        let mut doc = lock(&self.doc);
        let node = patch_of(&doc, id)?;
        let name = display_name(doc.tree(), node);
        let copy_name = copy_name(doc.tree(), &name);
        // A gesture on the patch being left ends first, as its own step.
        self.end_gesture(&mut doc);
        let (copy, commit) = doc
            .edit(&format!("Duplicate {name}"), |tx| {
                let category = format!("/{}", om::PATCHES);
                let mut order: Vec<NodeId> = tx
                    .at(category.as_str())
                    .map(|c| om::patches_in(c).iter().map(|p| p.id()).collect())
                    .unwrap_or_default();
                // rhizome's copy points the copy's links at its own
                // modulators and its chain and modulators orders at its own
                // nodes; a material stays the same material. A generator whose
                // material was removed reads the same nothing.
                let copy = tx.copy(node, category.as_str())?;
                tx.set_value(copy, om::PATCH_LABEL, Value::Text(copy_name))?;
                // The whole order, so the copy sits straight after the
                // original even when the original was missing from it.
                let at = order
                    .iter()
                    .position(|p| *p == node)
                    .map_or(order.len(), |i| i + 1);
                order.insert(at, copy);
                tx.set_order(category.as_str(), om::PATCH_ORDER, order)?;
                Ok(copy)
            })
            .map_err(err)?;
        self.make_current(copy);
        if commit.is_some() {
            self.sync(&doc, false);
        }
        let id = doc.projection().id_of(copy);
        drop(doc);
        self.changed();
        id.ok_or_else(|| "the copy did not compile".to_string())
    }

    /// Selects a patch in the scene view: it becomes current, and loops on
    /// its own while no track plays it. Not an edit: no undo step, no unsaved
    /// mark. What the tracks play never changes.
    pub fn select_patch(&self, id: u64) -> Result<(), String> {
        let mut doc = lock(&self.doc);
        let node = patch_of(&doc, id)?;
        let (same, selected) = {
            let sent = lock(&self.sent);
            (
                sent.plan.current == Some(node),
                sent.selected_track.is_none(),
            )
        };
        if same && selected {
            return Ok(());
        }
        // A gesture on an envelope of the patch being left ends with it.
        let ended = !same && self.end_gesture(&mut doc);
        self.make_current(node);
        self.sync(&doc, false);
        drop(doc);
        if ended {
            // Its step now exists, so the Undo title has changed.
            self.changed();
        }
        Ok(())
    }

    /// `patch` current and selected, with no track selected. Hold `doc`, and
    /// `sync` after.
    fn make_current(&self, patch: NodeId) {
        let mut sent = lock(&self.sent);
        sent.plan.current = Some(patch);
        sent.selected_track = None;
    }

    /// Sets what track `track` plays (its *Plays* picker, epic 10 story c) to
    /// the patch `id` names. One undo step, "Set Plays", and none when it
    /// already plays it. With that track selected the current patch follows,
    /// and the answer is true: the webview reads everything again.
    pub fn set_track_patch(&self, track: usize, id: u64) -> Result<bool, String> {
        let mut doc = lock(&self.doc);
        let node = patch_of(&doc, id)?;
        let tracks = om::tracks(doc.tree());
        let t = tracks
            .get(track)
            .copied()
            .ok_or_else(|| format!("there is no track {}", track + 1))?;
        if t.type_name() != om::TRACK {
            return Err("a drums track plays no patch".into());
        }
        if om::played_by(doc.tree(), t).map(|p| p.id()) == Some(node) {
            return Ok(false);
        }
        let t = t.id();
        let moved = {
            let sent = lock(&self.sent);
            sent.selected_track == Some(track) && sent.plan.current != Some(node)
        };
        // A gesture on the patch being left ends first, as its own step.
        let ended = moved && self.end_gesture(&mut doc);
        let (_, commit) = doc
            .edit("Set Plays", |tx| {
                tx.set_ref(t, om::TRACK_PATCH, Ref::here(node))
            })
            .map_err(err)?;
        if commit.is_some() {
            self.sync(&doc, false);
        }
        drop(doc);
        if commit.is_some() || ended {
            self.changed();
        }
        Ok(moved)
    }

    /// Ends an open envelope gesture, keeping what it did as its own step.
    /// True when one was open.
    fn end_gesture(&self, doc: &mut Document<Shard>) -> bool {
        let Some(old) = lock(&self.gesture).take() else {
            return false;
        };
        let _ = doc.end(old.id);
        true
    }

    // Files.

    /// Writes the session to `path` in rhizome's format, and remembers it.
    /// The file carries every track's mute and solo, written into a copy of
    /// the tree (`with_mix`): the live tree and its history never see them,
    /// and saving marks the session saved as ever.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let saved = (|| {
            let mut doc = lock(&self.doc);
            let text = {
                let sent = lock(&self.sent);
                with_mix(doc.tree(), &sent.mix)?
            };
            *lock(&self.pending) = Some(text);
            let saved = doc.save_as(path).map_err(err);
            // Never left for a later save: a failed write leaves it unused.
            lock(&self.pending).take();
            saved
        })();
        self.changed();
        saved
    }

    /// The session as a file would hold it, mute and solo included, without
    /// saving: the document's path and its unsaved mark are untouched.
    pub fn snapshot(&self) -> Result<String, String> {
        let doc = lock(&self.doc);
        let sent = lock(&self.sent);
        with_mix(doc.tree(), &sent.mix)
    }

    /// The file the session was opened from or last saved to.
    pub fn path(&self) -> Option<PathBuf> {
        self.read(|d| d.path().map(Path::to_path_buf))
    }

    pub fn is_unsaved(&self) -> bool {
        self.read(|d| d.is_unsaved())
    }

    /// Which `Untitled-N` the session is while it has no file.
    pub fn untitled_number(&self) -> u32 {
        self.untitled.load(Ordering::Relaxed)
    }

    /// Replaces the session with a new one at its defaults, `Untitled-{n}`,
    /// with an empty history. Decoded materials stay cached.
    pub fn new_document(&self, untitled: u32) -> Result<(), String> {
        let fresh = Document::<Shard>::new(self.store()).map_err(err)?;
        {
            let mut doc = lock(&self.doc);
            *doc = fresh;
            lock(&self.sent).mix.clear();
            // A gesture belonged to the document it was opened on.
            lock(&self.gesture).take();
            self.untitled.store(untitled, Ordering::Relaxed);
            self.sync(&doc, true);
        }
        self.changed();
        Ok(())
    }

    /// Replaces the session with the file at `path`. Its materials are decoded
    /// before anything changes, so a slow decode never shows a half-open
    /// document. A file in the old JSON format is refused with rhizome's own
    /// error.
    pub fn open(&self, path: &Path) -> Result<LoadReport, String> {
        let (doc, load) = Document::<Shard>::open(self.store(), path).map_err(err)?;
        let upgraded = self.upgraded.load(Ordering::Relaxed);
        let pool = doc.projection().pool.clone();
        for m in &pool.materials {
            // A file that has gone is simply absent from the cache.
            let _ = self.decode(&m.path);
        }
        let mut report = LoadReport {
            applied: doc.tree().len(),
            unknown: load.issues.iter().map(ToString::to_string).collect(),
            refused: doc.projection().refused(),
            upgraded,
            ..LoadReport::default()
        };
        {
            // Every track's patch sounds, so a material missing from any of
            // them is a silent track.
            let decoded = lock(&self.decoded);
            let plan = doc.projection();
            let missing = plan
                .track_patches
                .iter()
                .flatten()
                .filter_map(|p| plan.patch_plan(*p))
                .flat_map(|p| Generator::ALL.map(|g| p.wires.get(g)))
                .chain(Generator::ALL.map(|g| pool.wires.get(g)))
                .filter_map(|id| id.and_then(|id| pool.get(id)))
                .find(|m| !decoded.contains_key(&m.path));
            if let Some(m) = missing {
                report.sample_path = m.path.clone();
                report.sample_missing = true;
            }
        }
        {
            let mut current = lock(&self.doc);
            *current = doc;
            lock(&self.gesture).take();
            // The mutes and solos the file was saved with. The live tree keeps
            // them as loaded and nothing reads them there again: the next save
            // writes the session's over them.
            lock(&self.sent).mix = read_mix(current.tree());
            self.sync(&current, true);
        }
        self.changed();
        Ok(report)
    }

    /// The store every document of this session saves through.
    fn store(&self) -> MixedStore {
        MixedStore(Arc::clone(&self.pending), Arc::clone(&self.upgraded))
    }
}

/// What the clips draw of the pattern `is` picks on the plan's track `track`.
fn pattern_notes_at(
    plan: &Plan,
    track: usize,
    is: impl Fn(&tracker::PatternPlan) -> bool,
) -> Option<PatternNotes> {
    let t = plan.tracker.tracks.get(track)?;
    let pattern = t.song.as_ref()?.patterns.iter().find(|p| is(p))?;
    Some(PatternNotes::of(
        pattern,
        t.drums.as_ref().map(|k| k.lanes.len()),
    ))
}

/// Selects track `track`. A clip selected on another track is selected no
/// more, so its track shows its first clip's pattern again.
fn select_in(sent: &mut Sent, tree: &Tree, track: usize) {
    sent.selected_track = Some(track);
    let on = om::tracks(tree).get(track).map(|t| t.id());
    sent.selected_clip = sent
        .selected_clip
        .filter(|c| tree.get(*c).and_then(|c| c.parent()).map(|t| t.id()) == on);
}

/// Makes `clip`'s pattern the one its track shows in `plan`. False when there
/// is no such clip; one naming no pattern leaves the track as it was.
fn show_clip(plan: &mut Plan, tree: &Tree, clip: NodeId) -> bool {
    let Some(node) = tree.get(clip).filter(|n| n.type_name() == om::CLIP) else {
        return false;
    };
    let tracks = om::tracks(tree);
    let Some(at) = node
        .parent()
        .and_then(|on| tracks.iter().position(|t| t.id() == on.id()))
    else {
        return false;
    };
    let pattern = node.resolve(om::CLIP_PATTERN).map(|p| p.id());
    let tempo = plan.tracker.tempo;
    let Some(track) = plan.tracker.tracks.get_mut(at) else {
        return false;
    };
    let found = track.song.as_ref().and_then(|s| {
        s.patterns
            .iter()
            .position(|p| p.node.is_some() && p.node == pattern)
    });
    if let Some(i) = found {
        track.show(i, tempo);
    }
    true
}

/// `tree`'s text with every track's mute, solo and Preview from `mix` written
/// in, for the file. Written into a copy loaded from the tree's own text, matched by
/// place in the arrangement's order, so the tree itself is never touched.
fn with_mix(tree: &Tree, mix: &HashMap<NodeId, TrackMix>) -> Result<String, String> {
    let (mut copy, _) = Tree::load(&tree.serialise(), tree.registry().clone()).map_err(err)?;
    let want: Vec<TrackMix> = om::tracks(tree)
        .iter()
        .map(|t| mix.get(&t.id()).copied().unwrap_or_default())
        .collect();
    let nodes: Vec<(NodeId, (&str, &str), &str)> = om::tracks(&copy)
        .iter()
        .map(|t| (t.id(), om::mix_keys(t), om::preview_key(t)))
        .collect();
    copy.edit("Mute and solo", |tx| {
        for ((node, (mute, solo), preview), m) in nodes.iter().zip(&want) {
            tx.set_value(*node, mute, Value::Bool(m.mute))?;
            tx.set_value(*node, solo, Value::Bool(m.solo))?;
            // Label is written as nothing at all.
            if m.preview {
                tx.set_value(*node, preview, Value::Bool(true))?;
            } else {
                tx.reset(*node, *preview)?;
            }
        }
        Ok(())
    })
    .map_err(err)?;
    Ok(copy.serialise())
}

/// Every track's mute, solo and Preview as `tree` holds them: as a file was
/// saved.
fn read_mix(tree: &Tree) -> HashMap<NodeId, TrackMix> {
    om::tracks(tree)
        .iter()
        .map(|t| {
            let on = |key| t.value(key) == Some(Value::Bool(true));
            let (mute, solo) = om::mix_keys(t);
            (
                t.id(),
                TrackMix {
                    mute: on(mute),
                    solo: on(solo),
                    preview: on(om::preview_key(t)),
                },
            )
        })
        .collect()
}

/// What the audition plays: no notes.
fn free_schedule() -> Schedule {
    Schedule::with_capacity(0)
}

/// What every voice should play: the *k*-th melody track on voice *k*, its
/// patch, steps and fader; and a selected patch no track plays on
/// `AUDITION`, looping free, while that voice is spare and no track is
/// selected.
fn voicing(plan: &Plan, selected_track: Option<usize>, mode: PlayMode) -> [Voiced; VOICES] {
    let mut out: [Voiced; VOICES] = std::array::from_fn(|_| Voiced::default());
    let of = |patch: NodeId, on: bool, schedule: Schedule, gain: f32| {
        plan.patch_plan(patch).map(|p| Voiced {
            patch: Some(patch),
            values: p.values.clone(),
            modulation: p.modulation.clone(),
            wires: p.wires,
            on,
            schedule: Some(schedule),
            gain,
        })
    };
    // On its own the current patch plays on `AUDITION`, steps off, at unity,
    // and nothing else does, track or no track.
    if mode.is_alone() {
        if let Some(v) = plan
            .current
            .and_then(|c| of(c, false, free_schedule(), TRACK_GAIN_DEFAULT))
        {
            out[AUDITION] = v;
        }
        return out;
    }
    let melody = plan
        .tracker
        .tracks
        .iter()
        .zip(&plan.track_patches)
        .filter(|(t, _)| !t.is_drums())
        .take(VOICES);
    let mut tracks = 0;
    for (k, (track, patch)) in melody.enumerate() {
        tracks += 1;
        if let Some(patch) = patch {
            if let Some(v) = of(*patch, true, plan.tracker.voice(k), track.gain) {
                out[k] = v;
            }
        }
    }
    let audition = plan
        .current
        .filter(|c| selected_track.is_none() && !plan.track_patches.contains(&Some(*c)));
    if let Some(patch) = audition.filter(|_| tracks <= AUDITION) {
        if let Some(v) = of(patch, false, free_schedule(), TRACK_GAIN_DEFAULT) {
            out[AUDITION] = v;
        }
    }
    out
}

/// The slot of kit `held` each of `lanes` plays in, in their order. A lane
/// keeps the slot it holds; a slot whose lane has gone is let go first, and
/// each lane new to the kit takes the lowest free one. So reordering moves
/// no lane, and only an added or removed lane changes a slot. Lanes past
/// `MAX_LANES` get none.
fn assign_slots(held: &mut [Option<NodeId>; MAX_LANES], lanes: &[NodeId]) -> Vec<usize> {
    let lanes = &lanes[..lanes.len().min(MAX_LANES)];
    for slot in held.iter_mut() {
        if slot.is_some_and(|n| !lanes.contains(&n)) {
            *slot = None;
        }
    }
    lanes
        .iter()
        .map(|n| match held.iter().position(|s| *s == Some(*n)) {
            Some(v) => v,
            None => {
                let v = held
                    .iter()
                    .position(Option::is_none)
                    .expect("a slot for every lane");
                held[v] = Some(*n);
                v
            }
        })
        .collect()
}

/// A track's name by its slot, as the scene view and Undo show it: "Track 2"
/// by its place among the melody tracks, "Drums 1" among the drums.
pub fn track_name(slot: Slot) -> String {
    slot.name()
}

/// When a track's change from `a` to `b` is one setting moving, its undo
/// label and the key a drag coalesces under: the fader, Depth, Release or
/// Key only, or a drums track's switch, Tune or Decay.
fn one_setting(a: &Track, b: &Track) -> Option<(&'static str, &'static str)> {
    let same_duck = a.duck.settings() == b.duck.settings();
    if (a.length, &a.steps, &a.drums) == (b.length, &b.steps, &b.drums) {
        if same_duck {
            return Some(("Set Gain", "gain"));
        }
        if a.gain != b.gain {
            return None;
        }
        let (x, y) = (&a.duck, &b.duck);
        return match (
            x.depth != y.depth,
            x.release != y.release,
            x.key_only != y.key_only,
        ) {
            (true, false, false) => Some(("Set Depth", "depth")),
            (false, true, false) => Some(("Set Release", "release")),
            (false, false, true) => Some(("Set Key Only", "key-only")),
            _ => None,
        };
    }
    if !same_duck {
        return None;
    }
    let (Some(x), Some(y)) = (&a.drums, &b.drums) else {
        return None;
    };
    if a.gain != b.gain || a.length != b.length || x.lanes != y.lanes {
        return None;
    }
    match (x.on != y.on, x.tune != y.tune, x.decay != y.decay) {
        (true, false, false) => Some(("Set Drums", "drums")),
        (false, true, false) => Some(("Set Tune", "tune")),
        (false, false, true) => Some(("Set Decay", "decay")),
        _ => None,
    }
}

/// Every patch some track plays.
fn played_patches(tree: &rhizome_core::Tree) -> Vec<NodeId> {
    om::tracks(tree)
        .into_iter()
        .filter_map(|t| om::played_by(tree, t).map(|p| p.id()))
        .collect()
}

/// The patch a runtime id names.
fn patch_of(doc: &Document<Shard>, id: u64) -> Result<NodeId, String> {
    doc.projection()
        .node_of(id)
        .filter(|n| {
            doc.tree()
                .get(*n)
                .is_some_and(|p| p.type_name() == om::PATCH)
        })
        .ok_or_else(|| format!("there is no patch {id}"))
}

/// A patch's name as the scene view shows it.
fn display_name(tree: &rhizome_core::Tree, patch: NodeId) -> String {
    om::patches(tree)
        .iter()
        .enumerate()
        .find(|(_, p)| p.id() == patch)
        .map_or_else(|| "Patch".to_string(), |(i, p)| om::patch_name(p, i))
}

/// "Patch 2 copy", or "Patch 2 copy 2" when that is taken, as the Finder
/// names a duplicate.
fn copy_name(tree: &rhizome_core::Tree, name: &str) -> String {
    let taken: Vec<String> = om::patches(tree)
        .iter()
        .enumerate()
        .map(|(i, p)| om::patch_name(p, i))
        .collect();
    let first = format!("{name} copy");
    if !taken.contains(&first) {
        return first;
    }
    (2..)
        .map(|n| format!("{name} copy {n}"))
        .find(|c| !taken.contains(c))
        .unwrap_or(first)
}

/// An undo or redo commit's label without the word rhizome puts in front:
/// the webview says "Undid “Set Size”".
/// An envelope record, checked and ready to write as one edit.
struct EnvelopeWrites {
    name: String,
    mode: String,
    curve: serde_json::Value,
}

fn envelope_writes(env: &modulation::EnvelopeRecord) -> Result<EnvelopeWrites, String> {
    if !modulation::MODES.contains(&env.mode.as_str()) {
        return Err(format!("there is no envelope mode called “{}”", env.mode));
    }
    Ok(EnvelopeWrites {
        name: modulation::valid_name(&env.name, "an envelope")?,
        mode: env.mode.clone(),
        curve: om::curve_json(&env.curve),
    })
}

/// Label, mode and curve in one go, so the node's check sees the mode and the
/// curve together: an ADSR mode and a free curve never meet half-written.
fn write_envelope(tx: &mut Edit<'_>, node: NodeId, w: &EnvelopeWrites) -> rhizome_core::Result<()> {
    tx.put(node, "mod-env.label", Value::Text(w.name.clone()))?;
    tx.put(node, "mod-env.mode", Value::Choice(w.mode.clone()))?;
    tx.put(node, "mod-env.curve", Value::Shaped(w.curve.clone()))
}

fn bare(label: &str, word: &str) -> String {
    label.strip_prefix(word).unwrap_or(label).to_string()
}

/// How many modulators of `kind` a patch has.
fn count(tx: &Edit<'_>, patch: NodeId, kind: &str) -> usize {
    tx.at(patch).map_or(0, |p| {
        p.children().filter(|c| c.type_name() == kind).count()
    })
}

/// The patch modulator `node` lives in and its own name, quoted, for a
/// refusal.
fn modulator_words(tree: &rhizome_core::Tree, node: NodeId) -> (String, String) {
    let found = tree.get(node);
    let label = found.as_ref().and_then(|n| {
        let key = if n.type_name() == om::LFO {
            "lfo.label"
        } else {
            "mod-env.label"
        };
        match n.value(key) {
            Some(Value::Text(s)) => Some(s),
            _ => None,
        }
    });
    let patch = found.as_ref().and_then(|n| n.parent()).map(|p| p.id());
    (
        patch.map_or_else(
            || "a patch".into(),
            |p| format!("the patch \u{201c}{}\u{201d}", display_name(tree, p)),
        ),
        format!(
            "\u{201c}{}\u{201d}",
            label.unwrap_or_else(|| "This modulator".into())
        ),
    )
}

/// A new LFO in `patch`, named "LFO n".
fn new_lfo(tx: &mut Edit<'_>, patch: NodeId) -> rhizome_core::Result<NodeId> {
    let lfo = tx.add_lfo(patch)?;
    let n = count(tx, patch, om::LFO);
    tx.set_value(lfo, "lfo.label", Value::Text(format!("LFO {n}")))?;
    Ok(lfo)
}

/// A new global LFO, named "Global LFO n" by how many there are. A patch's
/// "LFO n" counts only its own.
fn new_global_lfo(tx: &mut Edit<'_>) -> rhizome_core::Result<NodeId> {
    let lfo = tx.add_global_lfo()?;
    let n = tx.at(format!("/{}", om::GLOBALS).as_str()).map_or(0, |c| {
        c.children().filter(|n| n.type_name() == om::LFO).count()
    });
    tx.set_value(lfo, "lfo.label", Value::Text(format!("Global LFO {n}")))?;
    Ok(lfo)
}

/// A new modulation envelope in `patch`, named "Mod envelope n".
fn new_envelope(tx: &mut Edit<'_>, patch: NodeId) -> rhizome_core::Result<NodeId> {
    let env = tx.add_mod_env(patch)?;
    let n = count(tx, patch, om::MOD_ENV);
    tx.set_value(
        env,
        "mod-env.label",
        Value::Text(format!("Mod envelope {n}")),
    )?;
    Ok(env)
}

/// Takes every link off `key` on `target`.
fn unlink(tx: &mut Edit<'_>, target: NodeId, key: &str) -> rhizome_core::Result<()> {
    let sources: Vec<NodeId> = tx
        .at(target)
        .map(|n| {
            n.bindings()
                .iter()
                .filter(|b| matches!(b.on, On::Value(k) if k.as_str() == key))
                .map(|b| b.source.id())
                .collect()
        })
        .unwrap_or_default();
    for s in sources {
        tx.unbind(target, On::Value(key.to_string()), s)?;
    }
    Ok(())
}

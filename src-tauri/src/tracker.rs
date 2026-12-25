//! The tracker: the level above the patch.
//!
//! A patch is an instrument, a sound with no clock. The tracker decides when
//! it plays (Georg, 2026-09-14: "so the tracker is one level up from the
//! patch"). It holds what belongs to the arrangement rather than to a sound: the
//! tempo, the swing, and tracks of steps. Loading a different patch leaves
//! the beat alone, and a patch never carries a pattern.
//!
//! **Several tracks, of two kinds** (epic 28). Every one sounds while the
//! transport runs.
//!
//! - **A melody track** plays its own patch: up to four bars of sixteen
//!   steps, each with its own pitch and hold, a fader (`gain`), and the
//!   patch it plays (`track.patch` in the tree; `patch` here is that patch's
//!   runtime id, for the webview's *Plays* pickers, and is never written
//!   back). Monophonic, as in a tracker: a new step cuts the last. Up to
//!   `shard_dsp::VOICES` of them.
//! - **A drums track** (story d) plays a synthesised kit: its lanes, each
//!   named, playing one drum and holding its own row of hits (`drums`, epic
//!   49), its own length, fader, switch, tune and decay, and no patch. Up to
//!   `shard_dsp::KITS` of them.
//!
//! **One order, two pools.** The tracks are one list, in the arrangement's
//! order `tracks`, and a drums track can sit anywhere in it. Each kind maps
//! to its own pool by its place among its own kind (`Slot`): the *k*-th
//! melody track plays on voice *k*, the *k*-th drums track on kit *k*. So
//! adding or moving a drums track never moves a melody track's voice.
//!
//! **Sidechain** (roadmap row 41): any track may be ducked by another, its
//! volume dipping on the key track's steps (`Duck`, `shard_dsp::duck`). A
//! drums track keys by its first kick lane.
//!
//! Saved in the same `.shard` file as the patch, in the arrangement node
//! (`object_model::write_tracker`).

use rhizome_core::NodeId;
use serde::{Deserialize, Serialize};
use shard_dsp::arrangement::{TRACK_GAIN_DEFAULT, TRACK_GAIN_MAX};
use shard_dsp::duck::{self, DEPTH_DEFAULT, RELEASE_DEFAULT_MS, RELEASE_MAX_MS, RELEASE_MIN_MS};
use shard_dsp::kit::{
    KitParams, KitPattern, LaneKind, DECAY_MAX, DECAY_MIN, HAT, HIT_MAX, KICK, MAX_LANES, SNARE,
    TUNE_RANGE,
};
use shard_dsp::schedule::{Event, Schedule, MAX_EVENTS, TICKS_PER_STEP};
use shard_dsp::steps::{HOLD_MAX, NUDGE_MAX_MS, PITCH_RANGE, STEPS, VELOCITY_MAX};
use shard_dsp::{StepParams, KITS, VOICES};

use crate::notes;

pub const TEMPO_MIN: f32 = 40.0;
pub const TEMPO_MAX: f32 = 240.0;
/// Of a sixteenth, the delay of every second one. The UI shows swing the
/// drum-machine way, 50 % straight to 75 % heavy, which is this value times
/// 50 plus 50: the pocket at 56 % is 0.12 (`design/drum-programming.md`).
pub const SWING_MAX: f32 = 0.5;
/// The lengths a new beat or a write is given, in sixteenths: up to four
/// bars.
pub const LENGTHS: [u32; 5] = [4, 8, 16, 32, 64];
/// The longest a pattern can be, in sixteenths: 256 bars.
pub const LENGTH_MAX: u32 = 256 * BAR as u32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tracker {
    pub tempo: f32,
    /// 0 to `SWING_MAX` of a sixteenth, on the even steps.
    pub swing: f32,
    /// Melody and drums tracks, in the arrangement's order.
    pub tracks: Vec<Track>,
}

/// Where a track plays: the *k*-th of its kind, on voice *k* or kit *k*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Melody(usize),
    Drums(usize),
}

impl Slot {
    /// The track's name as Shard shows it: "Track 2" by its place among the
    /// melody tracks, "Drums 1" among the drums, counted from 1.
    pub fn name(self) -> String {
        match self {
            Slot::Melody(k) => format!("Track {}", k + 1),
            Slot::Drums(k) => format!("Drums {}", k + 1),
        }
    }
}

/// Each track's slot, from whether each is a drums track, in order. The one
/// mapping from a track's place to its voice or kit: the session and the
/// meters both go through it.
pub fn slots(drums: impl IntoIterator<Item = bool>) -> Vec<Slot> {
    let (mut melody, mut kits) = (0, 0);
    drums
        .into_iter()
        .map(|is_drums| {
            if is_drums {
                kits += 1;
                Slot::Drums(kits - 1)
            } else {
                melody += 1;
                Slot::Melody(melody - 1)
            }
        })
        .collect()
}

/// A track's sidechain (roadmap row 41): the track whose steps dip its
/// volume, how deep, how long, and Key only.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Duck {
    /// The place of the track that ducks this one, as the session resolved
    /// its reference (`<kind>.duck`). Read only: a pick goes through
    /// `Session::set_track_duck`.
    pub by: Option<usize>,
    /// How far a full-velocity step of the key dips the volume, 0 to 1
    /// (silence); the step's velocity scales it.
    pub depth: f32,
    /// How long the dip takes to come back, in ms.
    pub release: f32,
    /// Silent, its steps still keying whatever it ducks: a ghost kick.
    pub key_only: bool,
}

impl Default for Duck {
    fn default() -> Self {
        Self {
            by: None,
            depth: DEPTH_DEFAULT,
            release: RELEASE_DEFAULT_MS,
            key_only: false,
        }
    }
}

impl Duck {
    /// What the webview may change through `set_tracker`: all but `by`.
    pub fn settings(&self) -> (f32, f32, bool) {
        (self.depth, self.release, self.key_only)
    }
}

/// Where a slot's engine channel is, as a duck's key names it.
fn key_of(slot: Slot) -> Option<duck::Key> {
    match slot {
        Slot::Melody(k) if k < VOICES => Some(duck::Key::Voice(k)),
        Slot::Drums(k) if k < KITS => Some(duck::Key::Kit(k)),
        _ => None,
    }
}

/// A drums track's kit: its lanes, in the grid's order, its switch and its
/// sound. Its length and fader are the track's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kit {
    /// Whether it plays. A new session's drums track starts off, as the
    /// Drums card did; Add Track › Drums arrives on.
    pub on: bool,
    /// Semitones, every drum together, up to `TUNE_RANGE` either way.
    pub tune: f32,
    /// A factor on every drum's decay, `DECAY_MIN` to `DECAY_MAX`.
    pub decay: f32,
    /// Its lanes (epic 49), at most `MAX_LANES`. A lane's place is the
    /// grid's; which kit slot plays it is the session's.
    pub lanes: Vec<KitLane>,
}

/// One lane of a kit (epic 49): its name, the drum it plays and its row of
/// hits, a velocity a step, zero for none, so several lanes land on one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KitLane {
    pub label: String,
    /// What it plays, by the name `lane.kind` stores (`kind_name`). Read
    /// only, as the label is: `set_tracker` writes only the hits.
    pub kind: String,
    pub hits: Vec<u8>,
    /// The material a `material` lane plays, by its runtime id, or none
    /// (silent). Read only, as `Track::patch` is: `Session::set_lane_plays`
    /// sets it.
    pub material: Option<u64>,
}

impl Default for KitLane {
    fn default() -> Self {
        Self {
            label: String::new(),
            kind: kind_name(LaneKind::Kick).into(),
            hits: vec![0; STEPS],
            material: None,
        }
    }
}

/// The lanes a new drums track is written with (epic 49): Kick, Snare, Hat
/// closed and Hat open. The open hat plays the hat until it has a sound of
/// its own.
pub const STANDARD_LANES: [(&str, LaneKind); 4] = [
    ("Kick", LaneKind::Kick),
    ("Snare", LaneKind::Snare),
    ("Hat closed", LaneKind::Hat),
    ("Hat open", LaneKind::Hat),
];

/// The name `lane.kind` stores for each drum.
pub fn kind_name(kind: LaneKind) -> &'static str {
    match kind {
        LaneKind::Kick => "kick",
        LaneKind::Snare => "snare",
        LaneKind::Hat => "hat",
        LaneKind::Material => "material",
    }
}

/// Every `lane.kind` there is, as `kind_name` names them.
pub const KIND_NAMES: [&str; 4] = ["kick", "snare", "hat", "material"];

/// What Add Lane calls a new lane, in turn, before it falls back on "Lane N".
pub const ADD_LANE_NAMES: [&str; 4] = ["Clap", "Tom low", "Tom high", "Crash"];

/// The drum a `lane.kind` names, or none for a name this build lacks.
pub fn lane_kind(name: &str) -> Option<LaneKind> {
    [
        LaneKind::Kick,
        LaneKind::Snare,
        LaneKind::Hat,
        LaneKind::Material,
    ]
    .into_iter()
    .find(|k| kind_name(*k) == name)
}

impl Default for Kit {
    /// The kit a new session has: off, with a beat in it on the kick, snare
    /// and closed hat, so switching it on does something.
    fn default() -> Self {
        let p = KitPattern::default();
        let q = KitParams::default();
        let mut kit = Self {
            on: q.on,
            tune: q.tune,
            decay: q.decay,
            lanes: Vec::new(),
        };
        kit.lanes = Self::standard_lanes();
        for (lane, slot) in kit.lanes.iter_mut().zip([KICK, SNARE, HAT]) {
            lane.hits = p.hits[slot].to_vec();
        }
        kit
    }
}

impl Kit {
    /// What Add Track › Drums adds: on, the standard lanes, an empty grid.
    pub fn blank() -> Self {
        Self {
            on: true,
            lanes: Self::standard_lanes(),
            ..Self::default()
        }
    }

    /// `STANDARD_LANES`, with no hits.
    fn standard_lanes() -> Vec<KitLane> {
        STANDARD_LANES
            .iter()
            .map(|(label, kind)| KitLane {
                label: (*label).into(),
                kind: kind_name(*kind).into(),
                hits: vec![0; STEPS],
                material: None,
            })
            .collect()
    }

    /// Its sound for the engine.
    pub fn params(&self) -> KitParams {
        KitParams {
            on: self.on,
            tune: self.tune,
            decay: self.decay,
        }
    }
}

/// Each lane in the slot of its place, for an engine handed the lanes in
/// their order, as a render with no session is.
#[cfg(test)]
pub const IN_ORDER: [usize; MAX_LANES] = [0, 1, 2, 3, 4, 5, 6, 7];

/// One note of a track's pattern (epic 63): where it starts and how long it
/// lasts, in ticks, on or off the grid. What a track holds; `Track::steps`
/// and a lane's `hits` are a view of these (`notes`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
pub struct Note {
    /// The tree node it was read from; none for a note made since, which the
    /// next write gives one. Not part of what a note is, so not compared.
    #[serde(skip)]
    pub node: Option<NodeId>,
    /// Ticks from the pattern's beginning.
    pub start: u32,
    /// Ticks it is held; zero is the patch's own Hold time, or a hit playing
    /// out.
    pub length: u32,
    pub pitch: i8,
    pub velocity: u8,
    /// False for a step switched off, which keeps its words.
    pub on: bool,
    /// The place of the lane it hits in its drums track's kit; none on a
    /// melody note.
    pub lane: Option<usize>,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            node: None,
            start: 0,
            length: 0,
            pitch: 0,
            velocity: VELOCITY_MAX,
            on: true,
            lane: None,
        }
    }
}

impl PartialEq for Note {
    fn eq(&self, o: &Self) -> bool {
        (
            self.start,
            self.length,
            self.pitch,
            self.velocity,
            self.on,
            self.lane,
        ) == (o.start, o.length, o.pitch, o.velocity, o.on, o.lane)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    /// Its pattern's length in sixteenths: 4, 8 or whole bars.
    pub length: u32,
    /// The step of the shown pattern that `steps` and the lanes' `hits`
    /// begin at: a pattern longer than them is shown that many at a time.
    #[serde(default)]
    pub first: u32,
    /// Its fader in the mix, 0 to `TRACK_GAIN_MAX`.
    pub gain: f32,
    /// The runtime id of the patch it plays, as the session compiled it.
    /// Read only: a pick goes through `Session::set_track_patch`.
    pub patch: Option<u64>,
    /// Its own name ("Sub bass"), trimmed; empty when it has none and shows
    /// its place ("Track 2"). Read only: a rename goes through
    /// `Session::rename_track`, and `write_tracker` never writes it, so a
    /// stale tracker sent back can't undo a rename.
    pub label: String,
    /// Every step the track can hold, `STEPS` of them, step one first: the
    /// view of `notes` the webview shows and sends back. Steps past `length`
    /// are kept, so shortening a track and lengthening it again gives them
    /// back. Blank on a drums track.
    pub steps: Vec<Step>,
    /// What the track holds (epic 63): its pattern's notes, melody notes or
    /// a drums track's hits, in start order. Never sent to the webview, which
    /// sends `steps` and `hits` back; `Session::set_tracker` merges that
    /// view into these. A track made from steps alone has none until
    /// `settle` makes them.
    #[serde(skip)]
    pub notes: Vec<Note>,
    /// A drums track's kit; none on a melody track.
    pub drums: Option<Kit>,
    /// Its sidechain: ducked by which track, and Key only.
    pub duck: Duck,
    /// Its patterns and the clips that play them, as read from the tree; none
    /// on a track made any other way. `length`, `steps`, `notes` and the
    /// lanes' `hits` are the shown pattern's. Never sent to the webview.
    #[serde(skip)]
    pub song: Option<Song>,
    /// The runtime id of the pattern its steps and hits are, which the
    /// webview sends back with them: steps of a pattern no longer shown are
    /// dropped (`Session::set_tracker`). None on a track with no pattern.
    pub pattern: Option<u64>,
    /// That pattern's node, where `write_track` writes them.
    #[serde(skip)]
    pub shown: Option<NodeId>,
}

/// A track's part of the song (epic 64).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub patterns: Vec<PatternPlan>,
    /// By start; two that overlap both play.
    pub clips: Vec<Clip>,
}

/// One of a track's patterns.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternPlan {
    /// Its name on its track: "A".
    pub label: String,
    /// Its node, and its runtime id, which `compile` fills in.
    pub node: Option<NodeId>,
    pub id: Option<u64>,
    /// In ticks.
    pub length: u32,
    pub notes: Vec<Note>,
}

/// A stretch of the song that plays one pattern, in ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clip {
    pub start: u32,
    pub length: u32,
    /// Where in the pattern it starts.
    pub offset: u32,
    /// The place in `Song::patterns`.
    pub pattern: usize,
}

/// A song's schedule goes round at its own length, so it is longer than any
/// place the transport reaches: a whole number of sixteenths, close to the
/// most a tick count holds.
pub const SONG_TICKS: u32 = u32::MAX / TICKS_PER_STEP * TICKS_PER_STEP;

/// The events of `clip` playing `pattern`, in time order: the pattern written
/// round and round from its offset and cut at the clip's end. A note keeps
/// its length. No more than one past a schedule's fill.
fn write_clip(clip: &Clip, pattern: &PatternPlan, drums: bool, slots: &[usize]) -> Vec<Event> {
    let len = pattern.length.max(TICKS_PER_STEP);
    let offset = clip.offset % len;
    let mut pass: Vec<Event> = notes::events(&pattern.notes, drums, slots)
        .filter(|e| e.tick < len)
        .map(|e| Event {
            tick: (e.tick + len - offset) % len,
            ..e
        })
        .collect();
    pass.sort_by_key(|e| (e.tick, e.lane));
    let mut out = Vec::new();
    let mut from = 0u64;
    while !pass.is_empty() && from < u64::from(clip.length) {
        for e in &pass {
            let at = from + u64::from(e.tick);
            if at >= u64::from(clip.length) || out.len() > MAX_EVENTS {
                return out;
            }
            out.push(Event {
                tick: clip.start.saturating_add(at as u32),
                ..*e
            });
        }
        from += u64::from(len);
    }
    out
}

/// One sixteenth of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// Whether it triggers the patch.
    pub on: bool,
    /// Semitones from the sample, up to `PITCH_RANGE` either way. Kept for a
    /// step that is off.
    pub pitch: i8,
    /// How long its note is held, in sixteenths; zero is the patch's own Hold
    /// time. Only heard while the patch's Length is Hold.
    pub hold: u8,
    /// How hard it plays, 0 to `VELOCITY_MAX`; full is the default, so a step
    /// never given one sounds as it always did.
    pub velocity: u8,
    /// Its timing in milliseconds, negative early and positive late, up to
    /// `NUDGE_MAX_MS`. The clock holds it to a fifth of a step.
    pub nudge: i8,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            on: false,
            pitch: 0,
            hold: 0,
            velocity: VELOCITY_MAX,
            nudge: 0,
        }
    }
}

impl Tracker {
    /// The sixteenth the song ends at: where its last clip does.
    pub fn end_step(&self) -> u64 {
        let end = self
            .tracks
            .iter()
            .filter_map(|t| t.song.as_ref())
            .flat_map(|s| &s.clips)
            .map(|c| u64::from(c.start) + u64::from(c.length))
            .max()
            .unwrap_or(0);
        end.div_ceil(u64::from(TICKS_PER_STEP))
    }
}

impl Default for Tracker {
    fn default() -> Self {
        let p = StepParams::default();
        Self {
            tempo: p.tempo_bpm,
            swing: p.swing,
            tracks: vec![Track::default(), Track::drums()],
        }
    }
}

impl Default for Track {
    /// A new session's first track: the pattern the engine starts with.
    fn default() -> Self {
        let p = StepParams::default();
        Self {
            length: p.length,
            first: 0,
            gain: TRACK_GAIN_DEFAULT,
            patch: None,
            label: String::new(),
            steps: (0..STEPS)
                .map(|i| Step {
                    on: (p.pattern >> i) & 1 == 1,
                    pitch: p.pitches[i],
                    hold: p.holds[i],
                    velocity: p.velocities[i],
                    nudge: p.nudges[i],
                })
                .collect(),
            notes: Vec::new(),
            drums: None,
            duck: Duck::default(),
            song: None,
            pattern: None,
            shown: None,
        }
    }
}

impl Track {
    /// What Add Track adds: sixteen empty steps at unity.
    pub fn blank() -> Self {
        Self {
            length: 16,
            first: 0,
            gain: TRACK_GAIN_DEFAULT,
            patch: None,
            label: String::new(),
            steps: vec![Step::default(); STEPS],
            notes: Vec::new(),
            drums: None,
            duck: Duck::default(),
            song: None,
            pattern: None,
            shown: None,
        }
    }

    /// A new session's drums track: today's Drums lane, off, with its beat.
    pub fn drums() -> Self {
        Self {
            drums: Some(Kit::default()),
            ..Self::blank()
        }
    }

    /// What Add Track › Drums adds: on, an empty grid, sixteen steps at unity.
    pub fn blank_drums() -> Self {
        Self {
            drums: Some(Kit::blank()),
            ..Self::blank()
        }
    }

    pub fn is_drums(&self) -> bool {
        self.drums.is_some()
    }

    /// Makes `notes` show what `steps` and the lanes' `hits` say, touching
    /// only the notes a step or hit shows differently (`notes::apply_steps`).
    /// What was read from the tree needs nothing, and a track made from steps
    /// alone gets its notes. Nudges are compared at `shown_at`, the tempo the
    /// view was read at, and a nudge changed is typed at `written_at`.
    pub fn settle(&mut self, shown_at: f32, written_at: f32) {
        match &self.drums {
            Some(kit) => {
                for (place, lane) in kit.lanes.iter().enumerate() {
                    notes::apply_hits(&mut self.notes, self.first, place, &lane.hits);
                }
            }
            None => notes::apply_steps(
                &mut self.notes,
                self.first,
                &self.steps,
                shown_at,
                written_at,
            ),
        }
    }

    /// Makes pattern `i` of its song the one `length`, `steps`, `notes` and
    /// the lanes' `hits` are, the steps as typed at `tempo_bpm`.
    pub fn show(&mut self, i: usize, tempo_bpm: f32) {
        let Some(p) = self.song.as_ref().and_then(|s| s.patterns.get(i)) else {
            return;
        };
        self.length = (p.length / TICKS_PER_STEP).clamp(1, LENGTH_MAX);
        self.notes.clone_from(&p.notes);
        self.pattern = p.id;
        self.shown = p.node;
        self.turn(0, tempo_bpm);
    }

    /// Makes `steps` and the lanes' `hits` show the page of the pattern that
    /// holds step `first`, `STEPS` steps of it read from its notes.
    pub fn turn(&mut self, first: u32, tempo_bpm: f32) {
        self.first = page_of(first, self.length);
        match &mut self.drums {
            Some(kit) => {
                for (at, lane) in kit.lanes.iter_mut().enumerate() {
                    lane.hits = notes::hits_view(&self.notes, self.first, at);
                }
            }
            None => self.steps = notes::steps_view(&self.notes, self.first, tempo_bpm),
        }
    }

    /// The step of `steps` to light when the engine is `step` sixteenths into
    /// the song, or -1. In a song it is the place a clip of the shown pattern
    /// has reached; with none playing it, or on another page, nothing is lit.
    /// A patch played on its own goes round at the pattern's length.
    pub fn light(&self, step: u32, in_song: bool) -> i32 {
        let place = match self.song.as_ref().filter(|_| in_song) {
            Some(song) => {
                let at = u64::from(step) * u64::from(TICKS_PER_STEP);
                let playing = song.clips.iter().find(|c| {
                    song.patterns
                        .get(c.pattern)
                        .is_some_and(|p| p.node == self.shown)
                        && at >= u64::from(c.start)
                        && at < u64::from(c.start) + u64::from(c.length)
                });
                let Some(c) = playing else { return -1 };
                let len = u64::from(self.length.max(1)) * u64::from(TICKS_PER_STEP);
                let into = (at - u64::from(c.start) + u64::from(c.offset)) % len;
                (into / u64::from(TICKS_PER_STEP)) as u32
            }
            None => step % self.length.max(1),
        };
        match place.checked_sub(self.first) {
            Some(k) if (k as usize) < STEPS => k as i32,
            _ => -1,
        }
    }

    /// What it plays, as the engine takes it: a melody track's notes, or a
    /// drums track's hits with each lane in the kit slot `slots` gives its
    /// place (a lane with no slot plays nothing). The song, each clip's
    /// pattern written out, `SONG_TICKS` long, so a track with no clips is
    /// silent. A track not read from the tree has no song and plays its
    /// pattern round and round.
    pub fn schedule(&self, slots: &[usize]) -> Schedule {
        let Some(song) = &self.song else {
            return self.pattern_schedule(slots);
        };
        let drums = self.is_drums();
        Schedule::from_events(
            song.clips.iter().flat_map(|c| {
                song.patterns
                    .get(c.pattern)
                    .map(|p| write_clip(c, p, drums, slots))
                    .unwrap_or_default()
            }),
            SONG_TICKS,
        )
    }

    /// The shown pattern alone, going round at its own length.
    pub fn pattern_schedule(&self, slots: &[usize]) -> Schedule {
        notes::schedule(&self.notes, self.is_drums(), slots, self.length)
    }

    /// How many notes its song writes out (its pattern's, without a song):
    /// more than `shard_dsp::schedule::MAX_EVENTS` is more than a schedule
    /// holds.
    pub fn event_count(&self) -> usize {
        let drums = self.is_drums();
        let plays = |n: &&Note| n.on && n.lane.is_some() == drums;
        let Some(song) = &self.song else {
            return self.notes.iter().filter(plays).count();
        };
        song.clips
            .iter()
            .filter_map(|c| Some((c, song.patterns.get(c.pattern)?)))
            .map(|(c, p)| {
                let len = p.length.max(TICKS_PER_STEP);
                p.notes
                    .iter()
                    .filter(plays)
                    .filter(|n| n.start < len)
                    .map(|n| (n.start + len - c.offset % len) % len)
                    .filter(|first| *first < c.length)
                    .map(|first| ((c.length - first - 1) / len + 1) as usize)
                    .sum::<usize>()
            })
            .sum()
    }
}

/// The nearest length a pattern can be set to: 4, 8, or whole bars up to
/// `LENGTH_MAX`, the shorter on a tie.
pub fn snap_length(length: u32) -> u32 {
    let bar = BAR as u32;
    if length <= bar {
        [4, 8, bar]
            .into_iter()
            .min_by_key(|n| n.abs_diff(length))
            .unwrap_or(bar)
    } else {
        ((length.min(LENGTH_MAX) + bar / 2 - 1) / bar) * bar
    }
}

/// The first step of the page that holds step `first` of a pattern `length`
/// steps long; past its end, its last page's.
pub fn page_of(first: u32, length: u32) -> u32 {
    let page = STEPS as u32;
    first.min(length.saturating_sub(1)) / page * page
}

/// A step brought into range.
fn clamp_step(step: &mut Step) {
    step.pitch = step.pitch.clamp(-PITCH_RANGE, PITCH_RANGE);
    step.hold = step.hold.min(HOLD_MAX);
    step.velocity = step.velocity.min(VELOCITY_MAX);
    step.nudge = step.nudge.clamp(-NUDGE_MAX_MS, NUDGE_MAX_MS);
}

impl Tracker {
    /// Brought into range: tempo and swing clamped, each length snapped to
    /// the nearest of 4, 8, 16, 32 and 64, each track padded or cut to exactly
    /// `STEPS` steps with pitches and holds in range, each fader in range, a
    /// kit's rows and sound in range, between one melody track and `VOICES`
    /// of them, and at most `KITS` drums tracks.
    /// Everything the UI or a hand-edited file sends passes through here
    /// before the engine hears it.
    pub fn sanitised(mut self) -> Self {
        let fallback = Self::default();
        self.tempo = if self.tempo.is_finite() {
            self.tempo.clamp(TEMPO_MIN, TEMPO_MAX)
        } else {
            fallback.tempo
        };
        self.swing = if self.swing.is_finite() {
            self.swing.clamp(0.0, SWING_MAX)
        } else {
            fallback.swing
        };
        if !self.tracks.iter().any(|t| !t.is_drums()) {
            self.tracks.insert(0, Track::default());
        }
        let (mut melody, mut kits) = (0, 0);
        self.tracks.retain(|t| {
            let count = if t.is_drums() { &mut kits } else { &mut melody };
            *count += 1;
            *count <= if t.is_drums() { KITS } else { VOICES }
        });
        let count = self.tracks.len();
        for (i, t) in self.tracks.iter_mut().enumerate() {
            let fallback = Duck::default();
            let d = &mut t.duck;
            d.by = d.by.filter(|b| *b != i && *b < count);
            d.depth = if d.depth.is_finite() {
                d.depth.clamp(0.0, 1.0)
            } else {
                fallback.depth
            };
            d.release = if d.release.is_finite() {
                d.release.clamp(RELEASE_MIN_MS, RELEASE_MAX_MS)
            } else {
                fallback.release
            };
            if let Some(kit) = &mut t.drums {
                t.patch = None;
                let fallback = Kit::default();
                kit.tune = if kit.tune.is_finite() {
                    kit.tune.clamp(-TUNE_RANGE, TUNE_RANGE)
                } else {
                    fallback.tune
                };
                kit.decay = if kit.decay.is_finite() {
                    kit.decay.clamp(DECAY_MIN, DECAY_MAX)
                } else {
                    fallback.decay
                };
                kit.lanes.truncate(MAX_LANES);
                for lane in &mut kit.lanes {
                    lane.hits.resize(STEPS, 0);
                    for hit in lane.hits.iter_mut() {
                        *hit = (*hit).min(HIT_MAX);
                    }
                }
            }
            t.length = snap_length(t.length);
            t.first = page_of(t.first, t.length);
            t.gain = if t.gain.is_finite() {
                t.gain.clamp(0.0, TRACK_GAIN_MAX)
            } else {
                TRACK_GAIN_DEFAULT
            };
            notes::sanitise(&mut t.notes);
            t.steps.resize(STEPS, Step::default());
            for step in &mut t.steps {
                clamp_step(step);
            }
        }
        self
    }

    /// Each track's name by its place, "Track 2" and "Drums 1": what the
    /// agent's queue and a saved payload say, whatever the labels.
    pub fn place_names(&self) -> Vec<String> {
        self.slots().into_iter().map(Slot::name).collect()
    }

    /// Each track's name as Shard shows it: its label, else its place.
    pub fn names(&self) -> Vec<String> {
        self.place_names()
            .into_iter()
            .zip(&self.tracks)
            .map(|(place, t)| {
                if t.label.is_empty() {
                    place
                } else {
                    t.label.clone()
                }
            })
            .collect()
    }

    /// Why `name` can't be track `track`'s label (none for a track about to
    /// be made), or none when it can: a name has to say one track, so it may
    /// not be another's label or place, nor "new" nor a number, which name a
    /// new track and a place in a write. Case doesn't tell names apart.
    pub fn label_refusal(&self, track: Option<usize>, name: &str) -> Option<String> {
        let name = name.trim();
        if name.eq_ignore_ascii_case("new") || name.parse::<f64>().is_ok() {
            return Some(format!(
                "\"{name}\" can't be a track's name: \"new\" and numbers name tracks in a write"
            ));
        }
        let shown = self.names();
        let places = self.place_names();
        let other = (0..self.tracks.len())
            .filter(|i| Some(*i) != track)
            .find(|&i| places[i].eq_ignore_ascii_case(name) || shown[i].eq_ignore_ascii_case(name));
        other.map(|i| {
            format!(
                "\"{name}\" is already the name of {}; name this track something else",
                self.describe(i)
            )
        })
    }

    /// A track as the agent is told of it: "Sub bass (Track 2)", or just
    /// "Track 2" when it has no label.
    pub fn describe(&self, track: usize) -> String {
        let place = self.place_names().swap_remove(track);
        match self.tracks.get(track).map(|t| t.label.as_str()) {
            Some(l) if !l.is_empty() => format!("{l} ({place})"),
            _ => place,
        }
    }

    /// Each track's slot, in order: which voice or kit plays it.
    pub fn slots(&self) -> Vec<Slot> {
        slots(self.tracks.iter().map(Track::is_drums))
    }

    /// Each track's slot and its sidechain as the engine takes it
    /// (`Engine::set_voice_duck`, `set_kit_duck`): its key track's place
    /// mapped to that track's voice or kit through its slot.
    pub fn ducks(&self) -> Vec<(Slot, duck::Duck)> {
        let slots = self.slots();
        self.tracks
            .iter()
            .zip(&slots)
            .map(|(t, slot)| {
                let d = &t.duck;
                let key = d.by.and_then(|b| slots.get(b)).copied().and_then(key_of);
                (
                    *slot,
                    duck::Duck {
                        key,
                        depth: d.depth,
                        release_ms: d.release,
                        key_only: d.key_only,
                    },
                )
            })
            .collect()
    }

    /// The melody tracks, in order: the *k*-th plays on voice *k*.
    pub fn melody(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(|t| !t.is_drums())
    }

    /// The drums tracks, in order: the *k*-th plays on kit *k*.
    pub fn drums(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(|t| t.is_drums())
    }

    /// The transport: the steps running, at the arrangement's tempo and
    /// swing (`Engine::set_transport`).
    pub fn transport(&self) -> StepParams {
        StepParams {
            on: true,
            tempo_bpm: self.tempo,
            swing: self.swing,
            ..StepParams::default()
        }
    }

    /// What the `k`-th drums track's kit plays: its hits as a schedule, its
    /// lanes in `slots` (`Track::schedule`), its sound and its fader; none
    /// when there is no such track.
    pub fn kit(&self, k: usize, slots: &[usize]) -> Option<(Schedule, KitParams, f32)> {
        let t = self.drums().nth(k)?;
        let kit = t.drums.as_ref()?;
        Some((t.schedule(slots), kit.params(), t.gain))
    }

    /// What voice `k` plays: the `k`-th melody track's notes as a schedule,
    /// or a blank track's when there is no such track.
    pub fn voice(&self, k: usize) -> Schedule {
        match self.melody().nth(k) {
            Some(t) => t.schedule(&[]),
            None => Track::blank().schedule(&[]),
        }
    }

    /// Without the songs a tree gives its tracks, to hold against a tracker
    /// that never was in one.
    #[cfg(test)]
    pub fn unsung(mut self) -> Self {
        for t in &mut self.tracks {
            t.song = None;
            t.pattern = None;
            t.shown = None;
        }
        self
    }

    /// Every track's notes made to show its steps and hits, at the tempo
    /// the steps are typed at. See `Track::settle`.
    pub fn settle(&mut self) {
        let tempo = self.tempo;
        for t in &mut self.tracks {
            t.settle(tempo, tempo);
        }
    }
}

/// A whole-pattern edit, for entering music faster than one step at a time
/// (roadmap row 23 d). Each acts on one track, the one the tracker shows. Each
/// is brought into range afterwards by `sanitised`, so a bad number cannot
/// put the tracker out of range.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    /// Empty bar `bar` (sixteen steps): no triggers, no pitch, no hold.
    ClearBar { bar: usize },
    /// Put these steps into bar `bar`, as copied from another.
    PasteBar { bar: usize, steps: Vec<Step> },
    /// Copy bar `from` over every other bar within the track's length.
    RepeatBar { from: usize },
    /// Play the pattern twice: copy the steps within the track's length after
    /// themselves and double the length. A pattern more than half of
    /// `LENGTH_MAX` long is left alone.
    Duplicate,
    /// Slide the steps within the track's length by `by` places, wrapping
    /// round: positive is later.
    Rotate { by: i32 },
    /// Move every pitch by `semis`, in the whole track or just one bar.
    Transpose { semis: i32, bar: Option<usize> },
}

/// Steps in a bar.
pub const BAR: usize = 16;

impl Tracker {
    /// What the edit is called in Undo.
    pub fn label_of(edit: &Edit) -> &'static str {
        match edit {
            Edit::ClearBar { .. } => "Clear Bar",
            Edit::PasteBar { .. } => "Paste Bar",
            Edit::RepeatBar { .. } => "Repeat Bar",
            Edit::Duplicate => "Double Pattern",
            Edit::Rotate { by } if *by < 0 => "Rotate Earlier",
            Edit::Rotate { .. } => "Rotate Later",
            Edit::Transpose { semis: 12, .. } => "Transpose Up an Octave",
            Edit::Transpose { semis: -12, .. } => "Transpose Down an Octave",
            Edit::Transpose { semis, .. } if *semis < 0 => "Transpose Down",
            Edit::Transpose { .. } => "Transpose Up",
        }
    }

    /// Apply a whole-pattern edit to track `track`, on its notes: a clear
    /// removes the notes starting in the bar, off the grid ones too; a
    /// repeat or duplicate copies notes, their places in the bar and their
    /// lengths kept; a rotate moves starts round the pattern by whole steps;
    /// a transpose moves pitches. A paste writes the pasted steps into the
    /// bar as a step edit does. Out-of-range bars, a track that does not
    /// exist and a drums track (whose grid has no pitches to move yet) are
    /// ignored rather than guessed at.
    pub fn apply(mut self, track: usize, edit: &Edit) -> Self {
        self = self.sanitised();
        let tempo = self.tempo;
        let Some(t) = self.tracks.get_mut(track).filter(|t| !t.is_drums()) else {
            return self;
        };
        // What the steps say that the notes don't yet, so the edit acts on
        // all of it.
        t.settle(tempo, tempo);
        // Bars count from the pattern's start, whatever page is shown.
        let bars = (t.length as usize / BAR).max(1);
        let reach = bars.max(STEPS / BAR);
        match edit {
            Edit::ClearBar { bar } if *bar < reach => notes::clear_bar(&mut t.notes, *bar),
            Edit::PasteBar { bar, steps } if *bar < reach => {
                let at = (bar * BAR) as u32;
                let mut view = notes::steps_view(&t.notes, at, tempo);
                for (dst, src) in view[..BAR].iter_mut().zip(steps) {
                    *dst = *src;
                    clamp_step(dst);
                }
                notes::apply_steps(&mut t.notes, at, &view, tempo, tempo);
            }
            Edit::RepeatBar { from } if *from < reach => {
                for bar in (0..bars).filter(|bar| bar != from) {
                    notes::copy_bar(&mut t.notes, *from, bar);
                }
            }
            Edit::Duplicate if t.length * 2 <= LENGTH_MAX => {
                notes::duplicate(&mut t.notes, t.length as usize);
                t.length *= 2;
            }
            Edit::Rotate { by } => {
                let n = t.length as usize;
                notes::rotate(&mut t.notes, n, by.rem_euclid(n as i32) as usize);
            }
            Edit::Transpose { semis, bar } => match bar {
                Some(b) if *b >= reach => {}
                _ => notes::transpose(&mut t.notes, *semis, *bar),
            },
            _ => {}
        }
        let mut next = self.sanitised();
        let t = &mut next.tracks[track];
        t.steps = notes::steps_view(&t.notes, t.first, tempo);
        next
    }
}

/// What the engine was handed before the notes were the truth (epic 63): a
/// melody track's steps as `StepParams` and a kit as a `KitPattern`. Kept for
/// tests, which hold `Track::schedule` to building the same events from the
/// notes as `Schedule::from_steps` and `from_kit` did from these.
#[cfg(test)]
pub mod oracle {
    use super::*;

    /// Voice `k`'s steps, as `Tracker::params` made them.
    pub fn params(t: &Tracker, k: usize) -> StepParams {
        let blank = Track::blank();
        let track = t.melody().nth(k).unwrap_or(&blank);
        let mut p = StepParams {
            on: true,
            tempo_bpm: t.tempo,
            length: track.length,
            swing: t.swing,
            pattern: 0,
            pitches: [0; STEPS],
            holds: [0; STEPS],
            velocities: [VELOCITY_MAX; STEPS],
            nudges: [0; STEPS],
        };
        for (i, step) in track.steps.iter().take(STEPS).enumerate() {
            p.pattern |= u64::from(step.on) << i;
            p.pitches[i] = step.pitch;
            p.holds[i] = step.hold;
            p.velocities[i] = step.velocity;
            p.nudges[i] = step.nudge;
        }
        p
    }

    /// A drums track's grid for the engine, as `Kit::pattern` made it.
    pub fn kit_pattern(t: &Track, slots: &[usize]) -> KitPattern {
        let kit = t.drums.as_ref().expect("a drums track");
        let mut hits = [[0u8; STEPS]; MAX_LANES];
        for (lane, &v) in kit.lanes.iter().zip(slots) {
            for (i, hit) in lane.hits.iter().take(STEPS).enumerate() {
                hits[v][i] = *hit;
            }
        }
        KitPattern {
            length: t.length,
            hits,
        }
    }

    /// Every track's notes as the engine plays them, held to what the steps
    /// and grids they came from give it.
    pub fn assert_notes_play_as_steps_did(t: &Tracker) {
        for (k, track) in t.melody().enumerate() {
            assert_eq!(
                track.pattern_schedule(&[]),
                Schedule::from_steps(&params(t, k)),
                "melody track {k}"
            );
        }
        for t_k in t.drums() {
            assert_eq!(
                t_k.pattern_schedule(&IN_ORDER),
                Schedule::from_kit(&kit_pattern(t_k, &IN_ORDER)),
                "a drums track"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::oracle;
    use super::*;
    use shard_dsp::schedule::{Event, TICKS_PER_STEP};

    /// A track from a pattern (bit 0 first) and nothing else set.
    fn track(length: u32, pattern: u64) -> Track {
        let mut t = Track {
            length,
            ..Track::default()
        };
        for (i, step) in t.steps.iter_mut().enumerate() {
            step.on = (pattern >> i) & 1 == 1;
        }
        t
    }

    #[test]
    fn nonsense_is_brought_into_range() {
        let mut t = Tracker {
            tempo: f32::NAN,
            swing: 9.0,
            tracks: vec![track(11, 0)],
        };
        t.tracks[0].steps = vec![
            Step {
                on: true,
                pitch: 99,
                hold: 99,
                velocity: 200,
                nudge: -99,
            };
            3
        ];
        let t = t.sanitised();
        assert_eq!(t.tempo, Tracker::default().tempo);
        assert_eq!(t.swing, SWING_MAX);
        assert_eq!(t.tracks[0].length, 8, "11 is nearest to 8");
        assert_eq!(t.tracks[0].steps.len(), STEPS, "padded to every step");
        assert_eq!(
            t.tracks[0].steps[0].pitch, PITCH_RANGE,
            "two octaves up at most"
        );
        assert_eq!(t.tracks[0].steps[0].hold, HOLD_MAX, "a bar at most");
        assert_eq!(t.tracks[0].steps[0].velocity, VELOCITY_MAX, "full at most");
        assert_eq!(
            t.tracks[0].steps[0].nudge, -NUDGE_MAX_MS,
            "fifty ms at most"
        );
        assert!(!t.tracks[0].steps[3].on, "the padding is empty steps");
        let fast = Tracker {
            tempo: 500.0,
            ..Tracker::default()
        };
        assert_eq!(fast.sanitised().tempo, TEMPO_MAX);
    }

    #[test]
    fn a_length_is_4_8_or_whole_bars() {
        for (asked, want) in [
            (1, 4),
            (6, 4),
            (7, 8),
            (20, 16),
            (25, 32),
            (48, 48),
            (100, 96),
            (999, 992),
            (u32::MAX, LENGTH_MAX),
        ] {
            let t = Tracker {
                tracks: vec![track(asked, 0)],
                ..Tracker::default()
            }
            .sanitised();
            assert_eq!(t.tracks[0].length, want, "{asked}");
        }
    }

    #[test]
    fn the_light_follows_the_clip_playing_the_shown_pattern() {
        let (a, b) = (NodeId::from_u128(1), NodeId::from_u128(2));
        let bar = BAR as u32 * TICKS_PER_STEP;
        let plan = |node, length| PatternPlan {
            label: String::new(),
            node: Some(node),
            id: None,
            length,
            notes: Vec::new(),
        };
        let clip = |start, length, offset, pattern| Clip {
            start,
            length,
            offset,
            pattern,
        };
        let mut t = Track {
            length: 128,
            shown: Some(b),
            song: Some(Song {
                patterns: vec![plan(a, bar), plan(b, 8 * bar)],
                clips: vec![clip(0, 4 * bar, 0, 0), clip(4 * bar, 16 * bar, 2 * bar, 1)],
            }),
            ..Track::blank()
        };
        assert_eq!(t.light(3, true), -1, "another pattern is playing");
        assert_eq!(t.light(64, true), 32, "bar 5 is the clip's bar 3");
        assert_eq!(t.light(64 + 48, true), -1, "on page 2");
        t.first = 64;
        assert_eq!(t.light(64 + 48, true), 16);
        assert_eq!(t.light(64, true), -1);
        assert_eq!(t.light(64 + 128 + 48, true), 16, "round the pattern");
        assert_eq!(t.light(320, true), -1, "past the last clip");
        assert_eq!(t.light(128 + 70, false), 6, "a patch on its own");
    }

    #[test]
    fn a_tracker_with_no_tracks_gets_one() {
        let t = Tracker {
            tracks: vec![],
            ..Tracker::default()
        }
        .sanitised();
        assert_eq!(t.tracks, vec![Track::default()]);
    }

    #[test]
    fn shortening_a_track_keeps_the_steps_past_its_end() {
        let t = Tracker {
            tracks: vec![track(4, 0b1000_0000_0001)],
            ..Tracker::default()
        }
        .sanitised();
        assert!(t.tracks[0].steps[11].on);
        // The note on step 12 is kept, and not played while the track is 4 long.
        let mut t = t;
        t.settle();
        assert_eq!(t.tracks[0].notes.len(), 2);
        assert_eq!(t.voice(0).events.len(), 1);
        assert_eq!(t.voice(0).length, 4 * TICKS_PER_STEP);
    }

    #[test]
    fn what_reaches_the_audio_thread_is_the_tracker_in_range() {
        // The path `apply_tracker` takes: bring into range, then store for
        // the callback to load once a block.
        let mut t = track(3, 0);
        t.steps = vec![
            Step {
                on: true,
                pitch: -100,
                hold: 3,
                velocity: 5,
                nudge: 7,
            };
            100
        ];
        let sent = Tracker {
            tempo: 500.0,
            swing: -1.0,
            tracks: vec![t],
        };
        let mut kept = sent.sanitised();
        kept.settle();
        assert_eq!(
            oracle::params(&kept, 0),
            StepParams {
                on: true,
                tempo_bpm: TEMPO_MAX,
                length: 4,
                swing: 0.0,
                pattern: u64::MAX,
                pitches: [-PITCH_RANGE; STEPS],
                holds: [3; STEPS],
                velocities: [5; STEPS],
                nudges: [7; STEPS],
            }
        );
        // And the notes play what those steps did: four steps of a 4-step
        // track, each a note held three sixteenths, 7 ms late at 240 bpm.
        let s = kept.voice(0);
        assert_eq!(s, Schedule::from_steps(&oracle::params(&kept, 0)));
        let late = (7.0f32 * 240.0 * 960.0 / 60_000.0).round() as u32;
        assert_eq!(
            s.events.iter().map(|e| e.tick).collect::<Vec<_>>(),
            (0..4)
                .map(|k| k * TICKS_PER_STEP + late)
                .collect::<Vec<_>>()
        );
        assert!(s.events.iter().all(|e| (e.length, e.velocity) == (720, 5)));
    }

    #[test]
    fn a_drums_tracks_kit_reaches_the_engine_in_range() {
        // A kit too long, too loud, too short in its rows, tuned and decayed
        // past its ends, and a patch it cannot play.
        let mut drums = Track::drums();
        drums.length = 30;
        drums.patch = Some(4);
        let lane = |hits: Vec<u8>| KitLane {
            hits,
            ..KitLane::default()
        };
        drums.drums = Some(Kit {
            on: true,
            tune: 40.0,
            decay: f32::NAN,
            lanes: vec![lane(vec![200; 3]), lane(vec![9; 100]), lane(Vec::new())],
        });
        let mut kept = Tracker {
            tracks: vec![track(16, 0), drums],
            ..Tracker::default()
        }
        .sanitised();
        kept.settle();
        assert_eq!(kept.tracks[1].patch, None);
        let (schedule, params, gain) = kept.kit(0, &IN_ORDER).expect("one drums track");
        assert_eq!(schedule.length, 32 * TICKS_PER_STEP);
        let mut hits = [[0; STEPS]; shard_dsp::kit::MAX_LANES];
        hits[KICK][..3].fill(HIT_MAX);
        hits[SNARE][..32].fill(9);
        assert_eq!(
            schedule,
            Schedule::from_kit(&KitPattern { length: 32, hits })
        );
        assert_eq!(
            params,
            KitParams {
                on: true,
                tune: TUNE_RANGE,
                decay: 1.0
            }
        );
        assert_eq!(gain, TRACK_GAIN_DEFAULT);
        assert_eq!(kept.kit(1, &IN_ORDER), None);
    }

    #[test]
    fn each_kind_plays_on_its_own_pool_by_its_place_among_its_kind() {
        // Melody, drums, melody, drums, drums: a drums track anywhere in the
        // order never moves a melody track's voice.
        let t = Tracker {
            tracks: vec![
                track(16, 0b1),
                Track::drums(),
                track(8, 0b11),
                Track::blank_drums(),
                Track::drums(),
            ],
            ..Tracker::default()
        };
        assert_eq!(
            t.slots(),
            vec![
                Slot::Melody(0),
                Slot::Drums(0),
                Slot::Melody(1),
                Slot::Drums(1),
                Slot::Drums(2)
            ]
        );
        let mut t = t;
        t.settle();
        let second = t.voice(1);
        assert_eq!(second.length, 8 * TICKS_PER_STEP);
        assert_eq!(second.events.len(), 2);
        assert!(
            t.kit(1, &IN_ORDER).unwrap().1.on,
            "Add Track › Drums arrives on"
        );
        assert_eq!(t.kit(0, &IN_ORDER).unwrap().1.on, Kit::default().on);
    }

    #[test]
    fn there_are_never_more_drums_tracks_than_kits_nor_none_to_play_a_patch() {
        let t = Tracker {
            tracks: vec![Track::blank_drums(); KITS + 2],
            ..Tracker::default()
        }
        .sanitised();
        assert_eq!(t.drums().count(), KITS);
        assert_eq!(t.melody().count(), 1, "a melody track is put first");
        assert!(!t.tracks[0].is_drums());
    }

    #[test]
    fn a_pattern_edit_leaves_a_drums_track_alone() {
        let t = Tracker::default();
        assert_eq!(
            t.clone().apply(1, &Edit::ClearBar { bar: 0 }),
            t.sanitised()
        );
    }

    #[test]
    fn a_new_session_has_a_melody_track_and_a_drums_track_switched_off() {
        let mut t = Tracker::default();
        t.settle();
        assert_eq!(t.slots(), vec![Slot::Melody(0), Slot::Drums(0)]);
        let (schedule, params, _) = t.kit(0, &IN_ORDER).unwrap();
        assert_eq!(schedule, Schedule::from_kit(&KitPattern::default()));
        assert!(!params.on);
        oracle::assert_notes_play_as_steps_did(&t);
    }

    #[test]
    fn each_track_plays_its_own_steps_at_the_songs_tempo() {
        let mut first = track(8, 0b1001);
        for step in &mut first.steps {
            step.pitch = 7;
            step.hold = 2;
            step.velocity = 64;
            step.nudge = -3;
        }
        let mut t = Tracker {
            tempo: 82.0,
            swing: 0.12,
            tracks: vec![first, track(4, 0b1)],
        };
        t.settle();
        let p = oracle::params(&t, 0);
        assert_eq!(
            (p.tempo_bpm, p.swing, p.length, p.pattern),
            (82.0, 0.12, 8, 0b1001)
        );
        // The notes play what those steps did, 3 ms early where it can be.
        assert_eq!(t.voice(0), Schedule::from_steps(&p));
        let first = t.voice(0);
        assert_eq!(first.events.len(), 2);
        assert!(first
            .events
            .iter()
            .all(|e| (e.pitch, e.length, e.velocity) == (7, 480, 64)));
        let second = t.voice(1);
        assert_eq!(
            (second.length, second.events.len()),
            (4 * TICKS_PER_STEP, 1)
        );
        // A track that is not there plays nothing.
        assert!(t.voice(5).events.is_empty());
        let transport = t.transport();
        assert!(transport.on);
        assert_eq!((transport.tempo_bpm, transport.swing), (82.0, 0.12));
    }

    #[test]
    fn a_new_track_is_sixteen_empty_steps_at_unity() {
        let t = Track::blank();
        assert_eq!(t.length, 16);
        assert_eq!(t.gain, TRACK_GAIN_DEFAULT);
        assert!(t.steps.iter().all(|s| *s == Step::default()));
        assert_eq!(t.steps.len(), STEPS);
    }

    #[test]
    fn there_are_never_more_tracks_than_voices_and_faders_stay_in_range() {
        let mut t = Tracker {
            tracks: vec![Track::blank(); VOICES + 3],
            ..Tracker::default()
        };
        t.tracks[0].gain = 9.0;
        t.tracks[1].gain = f32::NAN;
        let t = t.sanitised();
        assert_eq!(t.tracks.len(), VOICES);
        assert_eq!(t.tracks[0].gain, TRACK_GAIN_MAX);
        assert_eq!(t.tracks[1].gain, TRACK_GAIN_DEFAULT);
    }

    #[test]
    fn a_pattern_edit_acts_on_its_own_track_only() {
        let mut t = counted(16);
        t.tracks.push(t.tracks[0].clone());
        let edited = t.clone().apply(1, &Edit::ClearBar { bar: 0 });
        assert_eq!(edited.tracks[0], t.clone().sanitised().tracks[0]);
        assert!(edited.tracks[1].steps[..16].iter().all(|s| !s.on));
        // A track that does not exist changes nothing.
        assert_eq!(t.clone().apply(4, &Edit::Duplicate), t.sanitised());
    }

    #[test]
    fn the_last_of_sixty_four_steps_reaches_the_engine() {
        let mut t = track(64, 0);
        t.steps[63] = Step {
            on: true,
            pitch: -5,
            hold: 8,
            velocity: 40,
            nudge: -12,
        };
        let mut t = Tracker {
            tracks: vec![t],
            ..Tracker::default()
        }
        .sanitised();
        t.settle();
        let s = t.voice(0);
        assert_eq!(s.length, 64 * TICKS_PER_STEP);
        assert_eq!(s, Schedule::from_steps(&oracle::params(&t, 0)));
        assert_eq!(
            s.events,
            vec![Event {
                tick: 63 * TICKS_PER_STEP - 12 * 960 * 120 / 60_000,
                length: 8 * TICKS_PER_STEP,
                pitch: -5,
                velocity: 40,
                lane: 0,
                swung: true,
            }]
        );
    }

    #[test]
    fn a_track_survives_a_save_and_missing_fields_read_as_empty_steps() {
        let mut t = Tracker::default();
        t.tracks[0].steps[40] = Step {
            on: true,
            pitch: 7,
            hold: 3,
            velocity: 90,
            nudge: 15,
        };
        t.tracks[1].drums.as_mut().unwrap().lanes[1].hits[9] = 33;
        let text = serde_json::to_string(&t).unwrap();
        let back: Tracker = serde_json::from_str(&text).unwrap();
        assert_eq!(back, t);
        // A hand-written file with only what it needs.
        let small = r#"{"tracks":[{"length":8,"steps":[{"on":true},{"pitch":5}]}]}"#;
        let t: Tracker = serde_json::from_str(small).unwrap();
        let t = t.sanitised();
        assert!(t.tracks[0].steps[0].on);
        assert_eq!(t.tracks[0].steps[1].pitch, 5);
        assert_eq!(
            t.tracks[0].steps[1].velocity, VELOCITY_MAX,
            "a missing velocity is full"
        );
        assert_eq!(t.tracks[0].steps.len(), STEPS);
    }

    /// A track of `length` steps whose step `i` has pitch `i` and is on when
    /// `i` is even, so every position is told apart.
    fn counted(length: u32) -> Tracker {
        let mut t = track(length, 0);
        for (i, step) in t.steps.iter_mut().enumerate() {
            step.on = i % 2 == 0;
            step.pitch = (i as i8) % 20;
        }
        let mut t = Tracker {
            tracks: vec![t],
            ..Tracker::default()
        };
        t.settle();
        t
    }

    /// How a whole-pattern edit worked on the steps, before the notes were
    /// the truth: what the notes' edits are held to on a grid of steps.
    impl Tracker {
        fn apply_by_steps(mut self, track: usize, edit: &Edit) -> Self {
            self = self.sanitised();
            let Some(t) = self.tracks.get_mut(track).filter(|t| !t.is_drums()) else {
                return self;
            };
            let bars = (t.length as usize / BAR).max(1);
            let span = |bar: usize| bar * BAR..(bar + 1) * BAR;
            match edit {
                Edit::ClearBar { bar } if *bar < STEPS / BAR => {
                    for step in &mut t.steps[span(*bar)] {
                        *step = Step::default();
                    }
                }
                Edit::PasteBar { bar, steps } if *bar < STEPS / BAR => {
                    for (dst, src) in t.steps[span(*bar)].iter_mut().zip(steps) {
                        *dst = *src;
                    }
                }
                Edit::RepeatBar { from } if *from < STEPS / BAR => {
                    let source: Vec<Step> = t.steps[span(*from)].to_vec();
                    for bar in (0..bars).filter(|bar| bar != from) {
                        t.steps[span(bar)].copy_from_slice(&source);
                    }
                }
                Edit::Duplicate if (t.length as usize) * 2 <= STEPS => {
                    let n = t.length as usize;
                    t.steps.copy_within(..n, n);
                    t.length *= 2;
                }
                Edit::Rotate { by } => {
                    let n = (t.length as usize).min(STEPS);
                    let by = by.rem_euclid(n as i32) as usize;
                    t.steps[..n].rotate_right(by);
                }
                Edit::Transpose { semis, bar } => {
                    let range = match bar {
                        Some(b) if *b < STEPS / BAR => span(*b),
                        Some(_) => 0..0,
                        None => 0..STEPS,
                    };
                    for step in &mut t.steps[range] {
                        step.pitch = (i32::from(step.pitch) + semis)
                            .clamp(-i32::from(PITCH_RANGE), i32::from(PITCH_RANGE))
                            as i8;
                    }
                }
                _ => {}
            }
            self.sanitised()
        }
    }
    #[test]
    fn edits_on_notes_do_to_a_grid_what_edits_on_steps_did() {
        let edits = [
            Edit::ClearBar { bar: 0 },
            Edit::ClearBar { bar: 1 },
            Edit::ClearBar { bar: 9 },
            Edit::PasteBar {
                bar: 1,
                steps: counted(16).tracks[0].steps[..BAR].to_vec(),
            },
            Edit::RepeatBar { from: 0 },
            Edit::RepeatBar { from: 1 },
            Edit::Duplicate,
            Edit::Rotate { by: 1 },
            Edit::Rotate { by: -3 },
            Edit::Rotate { by: 40 },
            Edit::Transpose {
                semis: 5,
                bar: None,
            },
            Edit::Transpose {
                semis: -100,
                bar: None,
            },
            Edit::Transpose {
                semis: 2,
                bar: Some(1),
            },
            Edit::Transpose {
                semis: 2,
                bar: Some(7),
            },
        ];
        for length in [4, 8, 16, 32, 64] {
            let mut base = counted(length);
            for (i, step) in base.tracks[0].steps.iter_mut().enumerate() {
                step.hold = (i % 5) as u8;
                step.velocity = 20 + (i % 100) as u8;
            }
            base.settle();
            for edit in &edits {
                // Past the 64 steps there is nothing for the oracle to copy to.
                if *edit == Edit::Duplicate && length * 2 > STEPS as u32 {
                    continue;
                }
                let mut by_notes = base.clone().apply(0, edit);
                let by_steps = base.clone().apply_by_steps(0, edit);
                assert_eq!(
                    by_notes.tracks[0].steps, by_steps.tracks[0].steps,
                    "{edit:?} on {length} steps"
                );
                assert_eq!(by_notes.tracks[0].length, by_steps.tracks[0].length);
                // What the engine is handed is what the steps would have given.
                by_notes.settle();
                assert_eq!(
                    by_notes.voice(0),
                    Schedule::from_steps(&oracle::params(&by_steps, 0)),
                    "{edit:?} on {length} steps, as played"
                );
            }
        }
    }

    #[test]
    fn clearing_a_bar_empties_only_that_bar() {
        let t = counted(32).apply(0, &Edit::ClearBar { bar: 1 });
        let steps = &t.tracks[0].steps;
        assert!(steps[16..32].iter().all(|s| *s == Step::default()));
        assert_eq!(steps[3].pitch, 3, "the first bar is untouched");
        assert!(steps[2].on);
    }

    #[test]
    fn pasting_a_bar_puts_the_copied_steps_there() {
        let source = counted(16).tracks[0].steps[..BAR].to_vec();
        let t = counted(32).apply(0, &Edit::ClearBar { bar: 1 }).apply(
            0,
            &Edit::PasteBar {
                bar: 1,
                steps: source.clone(),
            },
        );
        assert_eq!(&t.tracks[0].steps[16..32], &source[..]);
    }

    #[test]
    fn duplicating_plays_the_pattern_twice_and_stops_at_the_longest_track() {
        let one_bar = counted(16);
        let t = one_bar.clone().apply(0, &Edit::Duplicate);
        assert_eq!(t.tracks[0].length, 32);
        assert_eq!(&t.tracks[0].steps[16..32], &one_bar.tracks[0].steps[..16]);
        assert_eq!(&t.tracks[0].steps[..16], &one_bar.tracks[0].steps[..16]);
        let short = counted(4).apply(0, &Edit::Duplicate);
        assert_eq!(short.tracks[0].length, 8);
        assert_eq!(&short.tracks[0].steps[4..8], &short.tracks[0].steps[..4]);
        let four = counted(64).apply(0, &Edit::Duplicate);
        assert_eq!(four.tracks[0].length, 128, "past what the steps hold");
        assert_eq!(four.tracks[0].notes.len(), 128);
        let mut full = counted(64);
        full.tracks[0].length = LENGTH_MAX;
        assert_eq!(full.clone().apply(0, &Edit::Duplicate), full);
    }

    #[test]
    fn repeating_a_bar_fills_the_rest_of_the_track_and_no_further() {
        let t = counted(32).apply(0, &Edit::RepeatBar { from: 0 });
        let steps = &t.tracks[0].steps;
        assert_eq!(&steps[16..32], &steps[..16]);
        // Bars past the track's length are not touched.
        assert_eq!(steps[32].pitch, 12);
        let four = counted(64).apply(0, &Edit::RepeatBar { from: 1 });
        assert_eq!(&four.tracks[0].steps[..16], &four.tracks[0].steps[16..32]);
        assert_eq!(&four.tracks[0].steps[48..], &four.tracks[0].steps[16..32]);
    }

    #[test]
    fn rotating_slides_within_the_length_and_wraps() {
        let t = counted(8).apply(0, &Edit::Rotate { by: 1 });
        let steps = &t.tracks[0].steps;
        assert_eq!(steps[0].pitch, 7, "the last step came round to the front");
        assert_eq!(steps[1].pitch, 0);
        assert_eq!(steps[8].pitch, 8, "past the length is not moved");
        let back = counted(8).apply(0, &Edit::Rotate { by: -1 });
        assert_eq!(back.tracks[0].steps[7].pitch, 0);
        let full = counted(8).apply(0, &Edit::Rotate { by: 8 });
        assert_eq!(full, counted(8).sanitised());
    }

    #[test]
    fn transposing_moves_every_pitch_and_stops_at_the_range() {
        let t = counted(16).apply(
            0,
            &Edit::Transpose {
                semis: 5,
                bar: None,
            },
        );
        assert_eq!(t.tracks[0].steps[3].pitch, 8);
        let high = counted(16).apply(
            0,
            &Edit::Transpose {
                semis: 100,
                bar: None,
            },
        );
        assert_eq!(high.tracks[0].steps[3].pitch, PITCH_RANGE);
        let one = counted(32).apply(
            0,
            &Edit::Transpose {
                semis: 1,
                bar: Some(1),
            },
        );
        assert_eq!(one.tracks[0].steps[3].pitch, 3);
        assert_eq!(one.tracks[0].steps[17].pitch, 18);
    }

    #[test]
    fn a_bar_that_does_not_exist_changes_nothing() {
        let before = counted(16).sanitised();
        assert_eq!(counted(16).apply(0, &Edit::ClearBar { bar: 9 }), before);
        assert_eq!(counted(16).apply(0, &Edit::RepeatBar { from: 9 }), before);
        assert_eq!(
            counted(16).apply(
                0,
                &Edit::Transpose {
                    semis: 3,
                    bar: Some(7)
                }
            ),
            before
        );
    }

    #[test]
    fn an_edit_arrives_as_json_tagged_by_its_op() {
        let e: Edit = serde_json::from_str(r#"{"op":"transpose","semis":-12,"bar":null}"#).unwrap();
        assert_eq!(
            e,
            Edit::Transpose {
                semis: -12,
                bar: None
            }
        );
        let e: Edit = serde_json::from_str(r#"{"op":"clear_bar","bar":2}"#).unwrap();
        assert_eq!(e, Edit::ClearBar { bar: 2 });
    }
}

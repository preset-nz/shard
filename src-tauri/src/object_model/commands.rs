//! Shard's own POM commands: whole-track writes in the shape a model, a
//! script or a future CLI sends (`design/agent-tools.md`, "a tool is a
//! command"). Each runs against a `Document<Shard>` alone, with no session,
//! engine or webview, so the same payload does the same thing in the app's
//! agent panel, in a draft document and headless.
//!
//! - `shard.read_song`: the tempo, swing and every track, as JSON text.
//! - `shard.set_drums`: one drums track's whole grid, from General MIDI
//!   notes or lane names.
//! - `shard.set_melody`: one melody track's whole line, from MIDI notes.
//! - `shard.set_tempo`: tempo, and swing as a percentage.
//!
//! **One vocabulary: the one Shard shows.** A payload names its track as the
//! UI does, by its place, "Track 1" or "Drums 2", or by its own name, "Sub
//! bass" (`track.label`), in any case, or by a bare number counting
//! that command's kind from 1, or `"new"`; steps count from 1 to the track's
//! length, as the step strip shows them. A model, a script and a person
//! looking at the app all say "step 1 of Track 1" and mean the same thing,
//! so nothing between them translates. The document stays 0-based: the
//! conversion is here, at the payload, and `read_song` answers in the same
//! terms. What the selected track is belongs to the session, not the
//! document, so a caller that wants "the selected one" resolves it first.
//! Left out, a write makes a new track. A write may also send `name`: it
//! becomes the track's label and, when the write makes a new melody track's
//! patch, that patch's too, in the same undo step. Left out, the label stays.
//!
//! **Which pattern** (epic 64). A write of a track may send `pattern`: one of
//! its patterns by name ("B"), or `"new"` for another, which lands after the
//! track's last clip. Left out, it is the one the track shows here, its first
//! clip's; the agent's draft names the selected clip's (`target_pattern`).
//! Every clip of a pattern plays what is written into it.
//!
//! **A refusal is text for whoever sent it.** Every command is always
//! enabled, and refuses inside `run` with `Error::Payload`, whose message
//! says what to send instead: POM's `Disabled` carries only the id. Values
//! out of range are brought in, never refused, and the answer says so. The
//! one exception is a step 0: it says the sender counts from 0, so every
//! other step it sent is one early too, and the whole write is refused.

use rhizome_core::{Edit, NodeId, Ref, Value};
use rhizome_pom::{Commands, Document, Error as PomError, Outcome};
use serde::Deserialize;
use serde_json::{json, Value as Json};
use shard_dsp::fx::Kind as Fx;
use shard_dsp::kit::{LaneKind, MAX_LANES};
use shard_dsp::modulation::{MAX_RATE_HZ, MIN_RATE_HZ};
use shard_dsp::params::PARAMS;
use shard_dsp::schedule::{PPQN, TICKS_PER_STEP};
use shard_dsp::steps::{PITCH_RANGE, STEPS, VELOCITY_MAX};
use shard_dsp::{KITS, VOICES};

use super::{
    arrangement_node, spec, to_value, Shard, ShardEdit, BAR_TICKS, LANES as OM_LANES, PATCH_LABEL,
    PATTERN_LENGTH, SONG_BARS_MAX, TRACKS, TRACK_PATCH,
};
use crate::clips::{self, ClipEdit};
use crate::notes;
use crate::tracker::{
    lane_kind, Kit, KitLane, Note as TrackNote, Slot, Track, Tracker, LENGTHS, STANDARD_LANES,
    SWING_MAX,
};

pub const READ_SONG: &str = "shard.read_song";
pub const SET_DRUMS: &str = "shard.set_drums";
pub const SET_MELODY: &str = "shard.set_melody";
pub const SET_TEMPO: &str = "shard.set_tempo";

/// The note the built-in drone sounds at: A2, its lowest partial
/// (`source::drone`).
pub const DRONE_ROOT: i32 = 45;
/// The note a sample with no root is taken to sound at.
const UNKNOWN_ROOT: i32 = 60;

/// The velocity a hit or note sent without one plays at.
const DEFAULT_VELOCITY: u8 = 100;

/// Registers Shard's commands beside POM's built-in ones.
pub fn register(c: &mut Commands<Shard>) {
    let always = |_: &Document<Shard>, _: &Json| true;
    c.add(
        READ_SONG,
        |_| "Read the Song".into(),
        always,
        |d, _| Ok(Outcome::Text(song(d).to_string())),
    );
    c.add(
        SET_DRUMS,
        |_| "Set Drums".into(),
        always,
        |d, p| {
            set_drums(d, p)
                .map(Outcome::Text)
                .map_err(PomError::Payload)
        },
    );
    c.add(
        SET_MELODY,
        |_| "Set Melody".into(),
        always,
        |d, p| {
            melody(d, p, Role::Plain)
                .map(Outcome::Text)
                .map_err(PomError::Payload)
        },
    );
    c.add(
        SET_TEMPO,
        |_| "Set Tempo".into(),
        always,
        |d, p| {
            set_tempo(d, p)
                .map(Outcome::Text)
                .map_err(PomError::Payload)
        },
    );
    super::generate::register(c);
}

// Payloads. Forgiving: models write `midi_note` and `duration` unprompted.

/// Which track a write goes to: a place, or a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Place(usize),
    New,
}

/// Every track's name by its place ("Track 2"), in order. What a queued
/// payload says, so the same track is always the same payload; a label is
/// resolved to its place before it is queued.
pub fn track_names(t: &Tracker) -> Vec<String> {
    t.place_names()
}

/// The `name` a write sends: trimmed, none when absent or empty, refused when
/// too long or when it would not say one track (`Tracker::label_refusal`).
/// `track` is the place it goes to, none for a new track.
fn name_of(t: &Tracker, p: &Json, track: Option<usize>) -> Result<Option<String>, String> {
    let Some(name) = p.get("name").and_then(Json::as_str).map(str::trim) else {
        return Ok(None);
    };
    if name.is_empty() {
        return Ok(None);
    }
    let name = crate::modulation::valid_name(name, "a track")?;
    match t.label_refusal(track, &name) {
        Some(why) => Err(why),
        None => Ok(Some(name)),
    }
}

/// What a write's answer says about the name it gave.
fn named(label: &Option<String>, patch: bool) -> String {
    match label {
        Some(l) if patch => format!(". Named the track and its patch \"{l}\""),
        Some(l) => format!(". Named the track \"{l}\""),
        None => String::new(),
    }
}

/// The node at place `i` in the arrangement's tracks.
fn track_node(tx: &Edit<'_>, arr: NodeId, i: usize) -> Option<NodeId> {
    tx.at(arr)
        .and_then(|a| a.order(TRACKS).get(i).map(|n| n.id()))
}

/// The name of the track a write of this kind would add.
fn new_name(t: &Tracker, drums: bool) -> String {
    if drums {
        Slot::Drums(t.drums().count()).name()
    } else {
        Slot::Melody(t.melody().count()).name()
    }
}

fn kind(drums: bool) -> &'static str {
    if drums {
        "drums"
    } else {
        "melody"
    }
}

/// The track a write of drums (or melody) names in `track`: its place as
/// Shard shows it ("Track 1", "drums 2") or its own name ("Sub bass"), in
/// any case, a bare number counting tracks of that kind from 1, `"new"`, or
/// nothing for a new one. Refused, saying which tracks there are (each by its
/// name and its place), when it names none, names one of the other kind, or
/// names more than one (two share a name, or a name is another's place).
pub fn resolve(t: &Tracker, p: &Json, drums: bool) -> Result<Target, String> {
    let places = t.place_names();
    let have = || {
        if places.is_empty() {
            "the song has no tracks".to_string()
        } else {
            let all: Vec<String> = (0..places.len()).map(|i| t.describe(i)).collect();
            format!("the song has {}", all.join(", "))
        }
    };
    let wrong = |sent: &str| {
        format!(
            "track {sent} is not a track's name; name one as Shard shows it ({}), or send \"new\"",
            have().trim_start_matches("the song has ")
        )
    };
    let text = match p.get("track") {
        None | Some(Json::Null) => return Ok(Target::New),
        Some(Json::String(s)) => s.split_whitespace().collect::<Vec<_>>().join(" "),
        Some(Json::Number(n)) => n.to_string(),
        Some(other) => return Err(wrong(&other.to_string())),
    };
    if text.eq_ignore_ascii_case("new") {
        return Ok(Target::New);
    }
    // A bare number: the k-th track of this command's kind, from 1.
    let wanted = match text.parse::<f64>() {
        Ok(0.0) => {
            return Err(format!(
                "tracks count from 1, as Shard shows them: {}",
                have()
            ))
        }
        Ok(n) if n >= 1.0 && n.fract() == 0.0 => {
            let k = n as usize - 1;
            if drums {
                Slot::Drums(k).name()
            } else {
                Slot::Melody(k).name()
            }
        }
        Ok(_) => return Err(wrong(&text)),
        Err(_) => text.clone(),
    };
    let same = |a: &str| {
        a.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .eq_ignore_ascii_case(&wanted)
    };
    let found: Vec<usize> = (0..places.len())
        .filter(|&i| {
            same(&places[i]) || (!t.tracks[i].label.is_empty() && same(&t.tracks[i].label))
        })
        .collect();
    let place = match found.as_slice() {
        [one] => *one,
        [] => {
            let looks = wanted.to_ascii_lowercase();
            if looks.starts_with("track ") || looks.starts_with("drums ") {
                return Err(format!(
                    "there is no {wanted}; {}. Leave track out to write a new {} track",
                    have(),
                    kind(drums)
                ));
            }
            return Err(wrong(&format!("\"{text}\"")));
        }
        _ => {
            return Err(format!(
                "\"{wanted}\" names more than one track; {}. Name each track differently in Shard, then try again",
                have()
            ))
        }
    };
    if t.tracks[place].is_drums() != drums {
        let (other, tool) = if drums {
            ("melody", "make_bass, make_arp or set_melody")
        } else {
            ("drums", "make_drums or set_drums")
        };
        return Err(format!(
            "{} is a {other} track; use {tool} for it, or leave track out to write a new {} track",
            t.describe(place),
            kind(drums)
        ));
    }
    Ok(Target::Place(place))
}

/// Which of a track's patterns a write goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternTarget {
    /// The one the track shows.
    Shown,
    /// Its `Song::patterns[i]`.
    Place(usize),
    New,
}

/// The pattern a write of track `place` (none: a new track) names in
/// `pattern`: one of the track's by its name, in any case, `"new"`, or
/// nothing for the one it shows. Refused, saying which there are, when the
/// track has no pattern of that name.
pub fn target_pattern(
    t: &Tracker,
    place: Option<usize>,
    p: &Json,
) -> Result<PatternTarget, String> {
    let sent = match p.get("pattern") {
        None | Some(Json::Null) => return Ok(PatternTarget::Shown),
        Some(Json::String(s)) => s.trim(),
        Some(other) => {
            return Err(format!(
                "pattern {other} is not a pattern's name, or \"new\""
            ))
        }
    };
    if sent.is_empty() {
        return Ok(PatternTarget::Shown);
    }
    // A new track has one pattern, the one being written.
    if sent.eq_ignore_ascii_case("new") {
        return Ok(match place {
            Some(_) => PatternTarget::New,
            None => PatternTarget::Shown,
        });
    }
    let Some(i) = place else {
        return Err(format!(
            "a new track has no pattern \"{sent}\" yet; leave pattern out"
        ));
    };
    let patterns = t.tracks[i].song.as_ref().map_or(&[][..], |s| &s.patterns);
    if let Some(at) = patterns
        .iter()
        .position(|x| x.label.eq_ignore_ascii_case(sent))
    {
        return Ok(PatternTarget::Place(at));
    }
    let mut have: Vec<&str> = patterns.iter().map(|x| x.label.as_str()).collect();
    have.sort_unstable_by_key(|l| (l.len(), *l));
    Err(format!(
        "{} has no pattern \"{sent}\"; it has {}. Send one of those, or \"new\" for another",
        t.describe(i),
        if have.is_empty() {
            "none".to_string()
        } else {
            have.join(", ")
        }
    ))
}

/// Makes track `place` of `now` show the pattern `to`, so a write reads and
/// replaces that one. A new pattern shows empty, at the length of the one the
/// track showed.
fn show_target(now: &mut Tracker, place: Option<usize>, to: PatternTarget) {
    let tempo = now.tempo;
    let Some(t) = place.and_then(|i| now.tracks.get_mut(i)) else {
        return;
    };
    match to {
        PatternTarget::Shown => {}
        PatternTarget::Place(at) => t.show(at, tempo),
        PatternTarget::New => {
            t.notes.clear();
            t.pattern = None;
            t.shown = None;
            match &mut t.drums {
                Some(kit) => {
                    for lane in &mut kit.lanes {
                        lane.hits = vec![0; STEPS];
                    }
                }
                None => t.steps = notes::steps_view(&[], 0, tempo),
            }
        }
    }
}

/// An empty pattern of `length` steps on track `place`, and a clip of it in
/// the whole bars after the track's last one. Answers the pattern, and the
/// clip's first bar and how many it has, counted from 1.
fn add_pattern(
    tx: &mut Edit<'_>,
    arr: NodeId,
    place: usize,
    after: u32,
    length: u32,
) -> rhizome_core::Result<Option<NodeId>> {
    let start = after.next_multiple_of(BAR_TICKS);
    let ticks = length * TICKS_PER_STEP;
    let add = ClipEdit::Add {
        track: place,
        start,
        length: ticks.next_multiple_of(BAR_TICKS),
    };
    let Ok(Some(clip)) = clips::apply(tx, arr, &add)? else {
        return Ok(None);
    };
    let pattern = tx
        .at(clip)
        .and_then(|c| c.resolve(super::CLIP_PATTERN))
        .map(|p| p.id());
    if let Some(p) = pattern {
        tx.put(p, PATTERN_LENGTH, Value::Int(ticks.into()))?;
    }
    Ok(pattern)
}

/// Where a new pattern's clip of `length` steps goes on track `i`: the tick
/// its last clip ends on. Refused when the song has no room after it.
fn room_after(t: &Track, length: u32) -> Result<u32, String> {
    let end = t
        .song
        .as_ref()
        .and_then(|s| s.clips.iter().map(|c| c.start + c.length).max())
        .unwrap_or(0);
    let needs = (length * TICKS_PER_STEP).next_multiple_of(BAR_TICKS);
    if end.next_multiple_of(BAR_TICKS) + needs > SONG_BARS_MAX * BAR_TICKS {
        return Err(format!(
            "the song is at most {SONG_BARS_MAX} bars, so there is no room for another pattern; write over one the track has"
        ));
    }
    Ok(end)
}

/// The name a pattern made on track `place` got.
fn label_at(d: &Document<Shard>, place: usize, pattern: Option<NodeId>) -> String {
    d.projection()
        .tracker
        .tracks
        .get(place)
        .and_then(|t| t.song.as_ref())
        .and_then(|s| s.patterns.iter().find(|p| p.node == pattern))
        .map(|p| p.label.clone())
        .unwrap_or_default()
}

/// What a write's answer says about the pattern it went to.
fn pattern_said(
    d: &Document<Shard>,
    place: usize,
    to: PatternTarget,
    made: Option<NodeId>,
) -> String {
    let t = &d.projection().tracker.tracks[place];
    let patterns = t.song.as_ref().map_or(&[][..], |s| &s.patterns);
    match to {
        PatternTarget::New => {
            let label = label_at(d, place, made);
            let bar = t
                .song
                .as_ref()
                .and_then(|s| {
                    let at = s.patterns.iter().position(|p| p.node == made)?;
                    s.clips.iter().find(|c| c.pattern == at)
                })
                .map_or(1, |c| c.start / BAR_TICKS + 1);
            format!(
                ". It is a new pattern, \"{label}\", playing from bar {bar}; to change it, send pattern \"{label}\""
            )
        }
        // One pattern needs no naming.
        _ if patterns.len() < 2 => String::new(),
        PatternTarget::Place(at) => patterns
            .get(at)
            .map_or(String::new(), |p| format!(". Its pattern \"{}\"", p.label)),
        PatternTarget::Shown => patterns
            .iter()
            .find(|p| p.node == t.shown)
            .map_or(String::new(), |p| format!(". Its pattern \"{}\"", p.label)),
    }
}

/// A number the model may send as an integer, a float or a string.
pub(super) fn number(v: &Json) -> Option<f64> {
    match v {
        Json::Number(n) => n.as_f64(),
        Json::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|f: &f64| f.is_finite())
}

#[derive(Debug, Deserialize)]
struct Hit {
    #[serde(default)]
    step: Option<Json>,
    /// Where it falls, in sixteenths counted from 1 and fractional, for a hit
    /// between steps. Wins over `step`.
    #[serde(default)]
    at: Option<Json>,
    #[serde(default, alias = "note")]
    midi_note: Option<Json>,
    #[serde(default, alias = "drum", alias = "voice", alias = "instrument")]
    lane: Option<String>,
    #[serde(default)]
    velocity: Option<Json>,
}

#[derive(Debug, Deserialize)]
struct Note {
    #[serde(default)]
    step: Option<Json>,
    /// Where it starts, in sixteenths counted from 1 and fractional, for a
    /// note between steps. Wins over `step`.
    #[serde(default)]
    at: Option<Json>,
    #[serde(alias = "midi_note", alias = "pitch")]
    note: Json,
    #[serde(default)]
    velocity: Option<Json>,
    /// How long it lasts, in sixteenths, exact: what `read_song` answers.
    /// Wins over `hold` and `duration`; 0 is the patch's own Hold time.
    #[serde(default)]
    length: Option<Json>,
    /// In whole sixteenths.
    #[serde(default)]
    hold: Option<Json>,
    /// In quarter notes, as the eval's shape has it: 0.25 is one step.
    #[serde(default)]
    duration: Option<Json>,
}

fn list<T: for<'de> Deserialize<'de>>(p: &Json, key: &str) -> Result<Vec<T>, String> {
    let v = p
        .get(key)
        .ok_or_else(|| format!("missing \"{key}\": send the whole track as a list"))?;
    serde_json::from_value(v.clone()).map_err(|e| format!("\"{key}\" doesn't read: {e}"))
}

/// The length a payload asks for, snapped to one a track can have, or the
/// shortest that holds `last`, the last step written, or `keep`.
fn length_of(p: &Json, last: Option<usize>, keep: u32) -> u32 {
    let snap = |n: u32| {
        LENGTHS
            .iter()
            .copied()
            .min_by_key(|l| l.abs_diff(n))
            .unwrap_or(16)
    };
    match p.get("length").and_then(number) {
        Some(n) => snap(n.max(0.0).round() as u32),
        None => {
            let need = last.map_or(0, |s| s as u32 + 1);
            if need <= keep {
                keep
            } else {
                LENGTHS
                    .iter()
                    .copied()
                    .find(|l| *l >= need)
                    .unwrap_or(STEPS as u32)
            }
        }
    }
}

fn velocity(v: Option<&Json>) -> u8 {
    v.and_then(number)
        .map_or(DEFAULT_VELOCITY, |n| n.round().clamp(0.0, 127.0) as u8)
        .min(VELOCITY_MAX)
}

/// A step as sent, counted from 1, as the index the document holds (from
/// 0), if it is one: a whole number from 1.
fn step_of(v: &Json) -> Option<usize> {
    number(v)
        .filter(|n| *n >= 1.0 && n.fract() == 0.0)
        .map(|n| n as usize - 1)
}

/// Where a note or hit starts, in ticks from the pattern's beginning: `at`,
/// sixteenths counted from 1 and fractional, else `step`, a whole one.
/// None when it sends neither or sends one that isn't a place.
fn start_of(step: Option<&Json>, at: Option<&Json>) -> Option<u32> {
    match at {
        Some(a) => number(a)
            .filter(|n| *n >= 1.0)
            .map(|n| ((n - 1.0) * f64::from(TICKS_PER_STEP)).round() as u32),
        None => step.and_then(step_of).map(|s| s as u32 * TICKS_PER_STEP),
    }
}

/// The step a start falls in, for the length a track needs to hold it.
fn step_at(start: u32) -> usize {
    (start / TICKS_PER_STEP) as usize
}

/// Refuses a payload with a step 0 whole: a sender counting from 0 has every
/// step one early, so writing the rest would land them all wrong. The same
/// for an `at` of 0.
fn steps_from_one<'a>(steps: impl IntoIterator<Item = &'a Json>) -> Result<(), String> {
    if steps.into_iter().any(|v| number(v) == Some(0.0)) {
        return Err(
            "step 0 is not a step: steps count from 1, as Shard shows them, so a 16-step track runs 1 to 16 and its beats fall on 1, 5, 9 and 13. Send the whole track again counting from 1"
                .into(),
        );
    }
    Ok(())
}

/// A payload's `notes` key when it has one (what `read_song` answers when
/// the steps don't tell a track whole), else `key`.
fn list_key(p: &Json, key: &'static str) -> &'static str {
    if p.get("notes").is_some() {
        "notes"
    } else {
        key
    }
}

/// A place in sixteenths counted from 1, to four decimals: a tick is a
/// 240th of a sixteenth, so this is exact.
fn sixteenths(ticks: u32) -> f64 {
    (f64::from(ticks) / f64::from(TICKS_PER_STEP) * 10_000.0).round() / 10_000.0
}

// Drums.

/// The lane a General MIDI drum note plays on, if any.
pub fn lane_of_note(note: i64) -> Option<usize> {
    match note {
        35 | 36 => Some(0),
        37..=40 => Some(1),
        42 | 44 | 46 | 49..=59 => Some(2),
        _ => None,
    }
}

fn lane_of_name(name: &str) -> Option<usize> {
    let n = name.trim().to_ascii_lowercase();
    if n.contains("kick") || n.contains("bass drum") || n == "bd" {
        Some(0)
    } else if n.contains("snare") || n.contains("clap") || n.contains("rim") || n == "sd" {
        Some(1)
    } else if n.contains("hat")
        || n.contains("hh")
        || n.contains("cymbal")
        || n.contains("ride")
        || n.contains("crash")
    {
        Some(2)
    } else {
        None
    }
}

const LANES: [&str; 3] = ["kick", "snare", "hat"];

/// Writes a beat into a kit by kind (Georg, 2026-11-06): each drum's hits go
/// to the first lane of its kind, every kick, snare and hat lane is cleared
/// first, and a material lane is left as it was. A kind the kit has no lane
/// for gets one, labelled as `STANDARD_LANES` names it; a full kit is an error.
fn fill_by_kind(kit: &mut Kit, grid: &[[u8; STEPS]; 3]) -> Result<(), String> {
    for lane in &mut kit.lanes {
        if LANES.contains(&lane.kind.as_str()) {
            lane.hits = vec![0; STEPS];
        }
    }
    for (k, name) in LANES.iter().enumerate() {
        let at = match kit.lanes.iter().position(|l| l.kind == *name) {
            Some(at) => at,
            None => {
                if kit.lanes.len() >= MAX_LANES {
                    return Err(format!(
                        "this drums track's {MAX_LANES} lanes are full and none is a {name} lane, so the {name} hits can't be placed; leave the {name} out, or write a new drums track"
                    ));
                }
                kit.lanes.push(KitLane {
                    label: STANDARD_LANES[k].0.into(),
                    kind: (*name).into(),
                    hits: vec![0; STEPS],
                    material: None,
                });
                kit.lanes.len() - 1
            }
        };
        kit.lanes[at].hits = grid[k].to_vec();
    }
    Ok(())
}

/// Adds, in the open edit, a lane node for each of `kit`'s lanes the drums
/// track `node` doesn't have yet (they are at the end), so `write_tracker`
/// can write their hits by place.
fn add_missing_lanes(tx: &mut Edit<'_>, node: NodeId, kit: &Kit) -> rhizome_core::Result<()> {
    let have = tx.at(node).map_or(0, |n| n.order(OM_LANES).len());
    for lane in kit.lanes.iter().skip(have) {
        let kind = lane_kind(&lane.kind).unwrap_or(LaneKind::Kick);
        tx.add_lane(node, &lane.label, kind)?;
    }
    Ok(())
}

pub(super) fn set_drums(d: &mut Document<Shard>, p: &Json) -> Result<String, String> {
    let hits: Vec<Hit> = list(p, list_key(p, "hits"))?;
    steps_from_one(hits.iter().flat_map(|h| h.step.iter().chain(&h.at)))?;
    let now = d.projection().tracker.clone();
    let target = resolve(&now, p, true)?;
    let place = match target {
        Target::Place(i) => Some(i),
        Target::New => {
            if now.drums().count() >= KITS {
                return Err(format!(
                    "the song already has {KITS} drums tracks, the most it holds; write over one of them by its name"
                ));
            }
            None
        }
    };
    let name = place.map_or_else(|| new_name(&now, true), |i| track_names(&now)[i].clone());
    let label = name_of(&now, p, place)?;
    let mut now = now;
    let to = target_pattern(&now, place, p)?;
    show_target(&mut now, place, to);

    // Each hit as (drum, start in ticks, velocity); the same drum twice on
    // one start keeps the harder.
    let mut grid: Vec<(usize, u32, u8)> = Vec::new();
    let (mut ignored_notes, mut bad, mut odd_lanes, mut past) =
        (Vec::new(), 0usize, 0usize, Vec::new());
    let mut written = Vec::new();
    for h in &hits {
        let Some(start) = start_of(h.step.as_ref(), h.at.as_ref()) else {
            bad += 1;
            continue;
        };
        let by_name = h.lane.as_deref().and_then(lane_of_name);
        let note = h
            .midi_note
            .as_ref()
            .and_then(number)
            .map(|n| n.round() as i64);
        let lane = match (by_name, note) {
            (Some(l), _) => Some(l),
            (None, Some(n)) => {
                let l = lane_of_note(n);
                if l.is_none() {
                    ignored_notes.push(n);
                }
                l
            }
            (None, None) if h.lane.is_some() => {
                odd_lanes += 1;
                None
            }
            (None, None) => {
                bad += 1;
                None
            }
        };
        let Some(lane) = lane else { continue };
        if step_at(start) >= STEPS {
            past.push(start);
            continue;
        }
        let v = velocity(h.velocity.as_ref());
        if v > 0 {
            match grid.iter_mut().find(|g| (g.0, g.1) == (lane, start)) {
                Some(g) => g.2 = g.2.max(v),
                None => grid.push((lane, start, v)),
            }
            written.push(step_at(start));
        }
    }
    let keep = place.map_or(16, |i| now.tracks[i].length);
    let length = length_of(p, written.iter().max().copied(), keep);
    let cut = written.iter().filter(|s| **s as u32 >= length).count();
    grid.retain(|g| g.1 < length * TICKS_PER_STEP);

    // Computed before any edit, so a track that can't hold the beat is left alone.
    // The kit, with its lanes made, and the notes the track holds once the
    // write is done: the hits on a kick, snare or hat lane (off the grid
    // ones too) are replaced, a material lane's are left, and the lanes'
    // `hits` show the notes.
    let held = |i: Option<usize>| i.map_or(&[][..], |i| &now.tracks[i].notes[..]);
    let kit_of = |old: Option<&Kit>| -> Result<(Kit, Vec<TrackNote>), String> {
        let mut kit = old.cloned().unwrap_or_else(Kit::blank);
        kit.on = true;
        fill_by_kind(&mut kit, &[[0; STEPS]; 3])?;
        let first = |k: usize| kit.lanes.iter().position(|l| l.kind == LANES[k]);
        let mut out: Vec<TrackNote> = held(place)
            .iter()
            .filter(|n| {
                n.lane
                    .and_then(|l| kit.lanes.get(l))
                    .is_some_and(|l| !LANES.contains(&l.kind.as_str()))
            })
            .copied()
            .collect();
        for &(k, start, v) in &grid {
            out.push(TrackNote {
                start,
                velocity: v,
                lane: first(k),
                ..TrackNote::default()
            });
        }
        notes::sort(&mut out);
        notes::keep_nodes(held(place), &mut out);
        for (at, lane) in kit.lanes.iter_mut().enumerate() {
            lane.hits = notes::hits_view(&out, 0, at);
        }
        Ok((kit, out))
    };
    let arr = arr_of(d)?;
    let mut made = None;
    match place {
        Some(i) => {
            let after = match to {
                PatternTarget::New => Some(room_after(&now.tracks[i], length)?),
                _ => None,
            };
            let mut next = now.clone();
            let t = &mut next.tracks[i];
            let (kit, hits) = kit_of(t.drums.as_ref())?;
            t.drums = Some(kit);
            t.notes = hits;
            t.length = length;
            let mut next = next.sanitised();
            d.edit("Set Drums", |tx| {
                if let Some(after) = after {
                    made = add_pattern(tx, arr, i, after, length)?;
                    next.tracks[i].shown = made;
                }
                if let (Some(node), Some(kit)) = (track_node(tx, arr, i), &next.tracks[i].drums) {
                    add_missing_lanes(tx, node, kit)?;
                }
                tx.write_tracker(arr, &next)?;
                match (&label, track_node(tx, arr, i)) {
                    (Some(l), Some(node)) => tx.set_track_label(node, l),
                    _ => Ok(()),
                }
            })
            .map_err(|e| e.to_string())?;
        }
        None => {
            let (kit, hits) = kit_of(None)?;
            let track = Track {
                length,
                label: label.clone().unwrap_or_default(),
                drums: Some(kit),
                notes: hits,
                ..Track::blank()
            };
            d.edit("Set Drums", |tx| tx.add_track(arr, &track).map(|_| ()))
                .map_err(|e| e.to_string())?;
        }
    }

    let counts: Vec<String> = (0..3)
        .map(|l| {
            let n = grid.iter().filter(|g| g.0 == l).count();
            format!("{} {n}", LANES[l])
        })
        .collect();
    let mut out = format!(
        "Wrote {name}, switched on: {length} steps, {}",
        counts.join(", ")
    );
    out += &named(&label, false);
    if let Some(i) = place {
        out += &pattern_said(d, i, to, made);
    }
    ignored_notes.sort_unstable();
    ignored_notes.dedup();
    let notes: Vec<String> = ignored_notes.iter().map(i64::to_string).collect();
    if !notes.is_empty() {
        out += &format!(
            ". Ignored notes {} (only kick 35/36, snare 37-40, hats and cymbals 42/44/46/49-59 play)",
            notes.join(", ")
        );
    }
    if odd_lanes > 0 {
        out += &format!(". Ignored {odd_lanes} hits on a drum that isn't kick, snare or hat");
    }
    if bad > 0 {
        out += &format!(". Skipped {bad} hits without a step or a drum");
    }
    if cut > 0 || !past.is_empty() {
        out += &format!(
            ". Dropped {} hits past the track's {length} steps",
            cut + past.len()
        );
    }
    if target == Target::New {
        // Without this a model revising its answer writes another new track.
        out += &format!(". To change it, write over {name}");
    }
    Ok(out)
}

// Melody.

/// A MIDI note's frequency.
pub fn midi_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// The MIDI note nearest a frequency.
pub fn hz_midi(hz: f32) -> i32 {
    (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32
}

fn value(p: &crate::object_model::PatchPlan, id: &str) -> Option<f32> {
    PARAMS
        .iter()
        .position(|d| d.id == id)
        .and_then(|i| p.values.get(i).copied())
}

/// The note a step at pitch 0 sounds on a patch: FM's frequency when FM
/// plays, else the wired material's root (the drone's A2, or C4 for a sample
/// with none), moved by the material's octave. Answers whether it is a guess.
pub fn root_of(d: &Document<Shard>, patch: Option<NodeId>) -> (i32, bool) {
    let plan = d.projection();
    let Some(p) = patch.and_then(|n| plan.patch_plan(n)) else {
        return (DRONE_ROOT, false);
    };
    if p.generators.contains(&"fm") && value(p, "fm.on").unwrap_or(0.0) > 0.5 {
        return (hz_midi(value(p, "fm.freq").unwrap_or(110.0)), false);
    }
    let Some(m) = p.wires.material.and_then(|id| plan.pool.get(id)) else {
        return (DRONE_ROOT, false);
    };
    let octave = 12 * m.octave.round() as i32;
    match (m.root, &m.path) {
        (Some(r), _) => (i32::from(r) + octave, false),
        (None, None) => (DRONE_ROOT + octave, false),
        (None, Some(_)) => (UNKNOWN_ROOT + octave, true),
    }
}

/// `note − root`, folded by octaves into the pitch range, and whether it
/// had to be.
fn pitch_from(note: i32, root: i32) -> (i8, bool) {
    let range = i32::from(PITCH_RANGE);
    let mut p = note - root;
    let folded = !(-range..=range).contains(&p);
    while p > range {
        p -= 12;
    }
    while p < -range {
        p += 12;
    }
    (p as i8, folded)
}

/// The root a new track's patch gets: the lowest note when the line spans
/// two octaves or less, else its middle; within FM's frequency range.
fn new_root(notes: &[i32]) -> i32 {
    let (Some(lo), Some(hi)) = (notes.iter().min(), notes.iter().max()) else {
        return DRONE_ROOT;
    };
    let root = if hi - lo <= i32::from(PITCH_RANGE) {
        *lo
    } else {
        (lo + hi) / 2
    };
    // fm.freq runs 20 Hz to 2 kHz: MIDI 16 to 95.
    root.clamp(16, 95)
}

/// Whether a track's patch plays the built-in drone: FM off, and its
/// material the pool's sample with no file. Not when it has no patch.
pub fn plays_drone(d: &Document<Shard>, patch: Option<NodeId>) -> bool {
    let plan = d.projection();
    let Some(p) = patch.and_then(|n| plan.patch_plan(n)) else {
        return false;
    };
    if p.generators.contains(&"fm") && value(p, "fm.on").unwrap_or(0.0) > 0.5 {
        return false;
    }
    p.wires
        .material
        .and_then(|id| plan.pool.get(id))
        .is_some_and(|m| m.path.is_none())
}

/// What a melody write is for, which sets the sound a new track gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// Any line: `set_melody`.
    Plain,
    /// A bass from `make_bass`: round and low, with a touch of drive.
    Bass,
    /// An arp from `make_arp`: brighter, shorter notes, a little quieter.
    Arp,
}

/// What a new melody track's patch plays: an FM voice at `root`, notes held
/// as long as their steps say. The plain voice is the pattern-to-shard
/// skill's bass, the one voice the first listening tests had.
fn voice_rows(role: Role, root: i32) -> Vec<(&'static str, f32)> {
    let mut rows = vec![
        ("fm.on", 1.0),
        ("fm.freq", midi_hz(root as f32)),
        ("fm.ratio", 1.0),
        ("fm.index", 2.4),
        // Hold: a step's hold is its length.
        ("patch.length", 2.0),
    ];
    match role {
        Role::Plain => {}
        Role::Bass => rows.extend([
            ("fm.index", 2.0),
            ("fm.feedback", 0.12),
            ("env.attack", 2.0),
            ("env.decay", 220.0),
            ("env.sustain", 0.55),
            ("env.release", 50.0),
        ]),
        Role::Arp => rows.extend([
            ("fm.gain", 0.7),
            ("fm.ratio", 2.0),
            ("fm.index", 3.2),
            ("env.attack", 1.0),
            ("env.decay", 140.0),
            ("env.sustain", 0.15),
            ("env.release", 60.0),
        ]),
    }
    rows
}

/// The drive a new bass track's patch gets: overdrive, mixed in a third.
const BASS_DRIVE: [(&str, f32); 5] = [
    ("drive.on", 1.0),
    ("drive.mix", 0.35),
    ("drive.amount", 14.0),
    ("drive.tone", 2500.0),
    ("drive.type", 0.0),
];

/// What makes a new bass move: a driven ladder low-pass whose cutoff
/// follows a pluck envelope on every note, and a slow LFO on the FM index
/// that turns the tone over four bars. Links are shares of a row's range,
/// and the cutoff's is exponential: 0.28 is about 140 Hz, 0.66 about 1.9 kHz.
const BASS_LADDER: [(&str, f32); 4] = [
    ("ladder.on", 1.0),
    ("ladder.drive", 0.45),
    ("ladder.resonance", 0.45),
    ("ladder.cutoff", 600.0),
];
const BASS_SWEEP: (f32, f32) = (0.28, 0.66);
const BASS_INDEX_LFO: (f32, f32) = (0.12, 0.35);

/// The ladder, its envelope and the index LFO on a new bass `patch`, the
/// LFO one turn per four bars at `tempo`.
fn bass_movement(tx: &mut Edit<'_>, patch: NodeId, tempo: f32) -> rhizome_core::Result<()> {
    for (id, v) in BASS_LADDER {
        put_row(tx, patch, id, v)?;
    }
    let ladder = tx.section(patch, "ladder")?;
    let env = tx.add_mod_env(patch)?;
    tx.put(env, "mod-env.label", Value::Text("Mod envelope 1".into()))?;
    tx.link(ladder, "ladder.cutoff", env, BASS_SWEEP.0, BASS_SWEEP.1)?;

    let lfo = tx.add_lfo(patch)?;
    let rate = (tempo / 60.0 / 16.0).clamp(MIN_RATE_HZ, MAX_RATE_HZ);
    tx.put(lfo, "lfo.label", Value::Text("LFO 1".into()))?;
    tx.put(lfo, "lfo.rate", Value::Float(super::float(rate)))?;
    tx.put(lfo, "lfo.shape", Value::Choice("sine".into()))?;
    let fm = tx.section(patch, "fm")?;
    tx.link(fm, "fm.index", lfo, BASS_INDEX_LFO.0, BASS_INDEX_LFO.1)
}

/// Writes patch row `id` on `patch`, making its section when absent, the
/// value brought into range as `Session::set_param` does.
fn put_row(tx: &mut Edit<'_>, patch: NodeId, id: &str, v: f32) -> rhizome_core::Result<()> {
    let prefix = id.split('.').next().unwrap_or(id);
    let node = if prefix == super::PATCH {
        patch
    } else {
        tx.section(patch, prefix)?
    };
    let Some(def) = PARAMS.iter().find(|p| p.id == id) else {
        return Ok(());
    };
    match to_value(&spec(def), v) {
        Some(want) => tx.put(node, id, want),
        None => Ok(()),
    }
}

pub(super) fn melody(d: &mut Document<Shard>, p: &Json, role: Role) -> Result<String, String> {
    // The eval's shape called them notes, and `read_song` answers `notes`
    // when the steps don't tell a track whole: either way, the whole line.
    let payload: Vec<Note> = list(p, list_key(p, "steps"))?;
    steps_from_one(payload.iter().flat_map(|n| n.step.iter().chain(&n.at)))?;
    let now = d.projection().tracker.clone();
    let target = resolve(&now, p, false)?;
    let place = match target {
        Target::Place(i) => Some(i),
        Target::New => {
            if now.melody().count() >= VOICES {
                return Err(format!(
                    "the song already has {VOICES} melody tracks, the most it holds; write over one of them by its name"
                ));
            }
            None
        }
    };
    let name = place.map_or_else(|| new_name(&now, false), |i| track_names(&now)[i].clone());
    let label = name_of(&now, p, place)?;
    let mut now = now;
    let to = target_pattern(&now, place, p)?;
    show_target(&mut now, place, to);

    let mut bad = 0usize;
    let mut read: Vec<(u32, i32, u8, u32)> = Vec::new();
    for n in &payload {
        let (Some(start), Some(note)) = (start_of(n.step.as_ref(), n.at.as_ref()), number(&n.note))
        else {
            bad += 1;
            continue;
        };
        // Exact: ticks, whatever the sender counted in. A length of its own
        // may be 0, the patch's Hold; any other is at least one tick.
        let ticks = match (
            n.length.as_ref().and_then(number),
            n.hold.as_ref().and_then(number),
            n.duration.as_ref().and_then(number),
        ) {
            (Some(l), _, _) => (l * f64::from(TICKS_PER_STEP)).round().max(0.0),
            (None, Some(h), _) => h.round().max(1.0) * f64::from(TICKS_PER_STEP),
            (None, None, Some(q)) => (q * f64::from(PPQN)).round(),
            (None, None, None) => f64::from(TICKS_PER_STEP),
        };
        let longest = (STEPS as u32 * TICKS_PER_STEP) as f64;
        let ticks = if ticks > longest { longest } else { ticks };
        let explicit_zero = n.length.as_ref().and_then(number).is_some() && ticks == 0.0;
        let length = if explicit_zero {
            0
        } else {
            (ticks as u32).max(1)
        };
        read.push((
            start,
            note.round() as i32,
            velocity(n.velocity.as_ref()),
            length,
        ));
    }
    let past = read.iter().filter(|r| step_at(r.0) >= STEPS).count();
    read.retain(|r| step_at(r.0) < STEPS);
    let keep = place.map_or(16, |i| now.tracks[i].length);
    let length = length_of(p, read.iter().map(|r| step_at(r.0)).max(), keep);
    let cut = read
        .iter()
        .filter(|r| step_at(r.0) as u32 >= length)
        .count();
    read.retain(|r| (step_at(r.0) as u32) < length);

    let root = match place {
        Some(i) => root_of(d, d.projection().track_patches.get(i).copied().flatten()),
        None => (
            new_root(&read.iter().map(|r| r.1).collect::<Vec<_>>()),
            false,
        ),
    };
    let mut held: Vec<TrackNote> = Vec::new();
    let (mut folded, mut doubled) = (0usize, 0usize);
    for &(start, note, velocity, ticks) in &read {
        let (pitch, f) = pitch_from(note, root.0);
        folded += usize::from(f);
        let made = TrackNote {
            start,
            length: ticks,
            pitch,
            velocity,
            on: velocity > 0,
            ..TrackNote::default()
        };
        // Two notes on one start: a track plays one at a time, so the later
        // one stays.
        match held.iter_mut().find(|h| h.start == start) {
            Some(h) => {
                *h = made;
                doubled += 1;
            }
            None => held.push(made),
        }
    }
    notes::sort(&mut held);
    let old = place.map_or(&[][..], |i| &now.tracks[i].notes[..]);
    notes::keep_nodes(old, &mut held);
    // The steps are the view of the notes, so the write adds nothing to them.
    let steps = notes::steps_view(&held, 0, now.tempo);
    let count = held.iter().filter(|n| n.on).count();

    let arr = arr_of(d)?;
    let mut made = None;
    match place {
        Some(i) => {
            let after = match to {
                PatternTarget::New => Some(room_after(&now.tracks[i], length)?),
                _ => None,
            };
            let mut next = now.clone();
            next.tracks[i].steps = steps;
            next.tracks[i].notes = held;
            next.tracks[i].length = length;
            let mut next = next.sanitised();
            d.edit("Set Melody", |tx| {
                if let Some(after) = after {
                    made = add_pattern(tx, arr, i, after, length)?;
                    next.tracks[i].shown = made;
                }
                tx.write_tracker(arr, &next)?;
                match (&label, track_node(tx, arr, i)) {
                    (Some(l), Some(node)) => tx.set_track_label(node, l),
                    _ => Ok(()),
                }
            })
            .map_err(|e| e.to_string())?;
        }
        None => {
            let track = Track {
                length,
                steps,
                notes: held,
                label: label.clone().unwrap_or_default(),
                ..Track::blank()
            };
            let r = root.0;
            let tempo = now.tempo;
            d.edit("Set Melody", |tx| {
                // Its own patch, so a sound for it never changes a track
                // already playing: the material taken out, FM in.
                let patch = tx.new_patch()?;
                if let Some(l) = &label {
                    tx.set_value(patch, PATCH_LABEL, Value::Text(l.clone()))?;
                }
                let material = tx
                    .at(patch)
                    .and_then(|n| n.child("material"))
                    .map(|n| n.id());
                if let Some(m) = material {
                    tx.remove(m)?;
                }
                for (id, v) in voice_rows(role, r) {
                    put_row(tx, patch, id, v)?;
                }
                if role == Role::Bass {
                    let drive = tx.add_effect(patch, Fx::Drive)?;
                    for (id, v) in BASS_DRIVE {
                        let def = Fx::Drive.rows().iter().find(|r| r.id == id);
                        if let Some(want) = def.and_then(|def| to_value(&spec(def), v)) {
                            tx.put(drive, id, want)?;
                        }
                    }
                }
                if role == Role::Bass {
                    bass_movement(tx, patch, tempo)?;
                }
                let node = tx.add_track(arr, &track)?;
                tx.set_ref(node, TRACK_PATCH, Ref::here(patch))
            })
            .map_err(|e| e.to_string())?;
        }
    }

    let mut out = format!(
        "Wrote {name}: {count} notes over {length} steps, root note {}{}",
        root.0,
        if target == Target::New {
            match role {
                Role::Plain => ", on a new FM patch of its own",
                Role::Bass => ", on a new FM bass patch of its own, a ladder filter swept by an envelope on every note and an LFO turning its tone over four bars",
                Role::Arp => ", on a new FM arp patch of its own",
            }
        } else {
            ""
        }
    );
    out += &named(&label, target == Target::New);
    if let Some(i) = place {
        out += &pattern_said(d, i, to, made);
    }
    if root.1 {
        out += " (the sample's root isn't known, so C4 is assumed)";
    }
    if folded > 0 {
        out += &format!(
            ". Moved {folded} notes by octaves to within {PITCH_RANGE} semitones of the root"
        );
    }
    if doubled > 0 {
        out += &format!(
            ". {doubled} steps had two notes; a track plays one at a time, so the later one stayed"
        );
    }
    if bad > 0 {
        out += &format!(". Skipped {bad} steps without a step number or a note");
    }
    if cut + past > 0 {
        out += &format!(
            ". Dropped {} notes past the track's {length} steps",
            cut + past
        );
    }
    if target == Target::New {
        // Without this a model revising its answer writes another new track.
        out += &format!(". To change it, write over {name}");
    }
    Ok(out)
}

// Tempo.

pub(super) fn set_tempo(d: &mut Document<Shard>, p: &Json) -> Result<String, String> {
    let bpm = p
        .get("bpm")
        .and_then(number)
        .ok_or_else(|| "missing \"bpm\": the tempo in beats per minute".to_string())?;
    let mut next = d.projection().tracker.clone();
    next.tempo = bpm as f32;
    if let Some(s) = p.get("swing").and_then(number) {
        next.swing = swing_from_percent(s as f32);
    }
    let next = next.sanitised();
    let arr = arr_of(d)?;
    d.edit("Set Tempo", |tx| tx.write_tracker(arr, &next))
        .map_err(|e| e.to_string())?;
    let mut out = format!(
        "tempo is {} bpm, swing {} %",
        next.tempo,
        swing_percent(next.swing)
    );
    if (next.tempo - bpm as f32).abs() > 0.01 {
        out += &format!(" ({bpm} is outside 40 to 240)");
    }
    Ok(out)
}

/// Swing as the UI shows it, 50 % straight to 75 % heavy, as the tracker
/// holds it: of a sixteenth, 0 to `SWING_MAX`.
pub fn swing_from_percent(p: f32) -> f32 {
    ((p - 50.0) / 50.0).clamp(0.0, SWING_MAX)
}

pub fn swing_percent(s: f32) -> f32 {
    (s * 50.0 + 50.0).round()
}

// Reading.

/// The song in the shape the write commands take: tempo, swing in percent,
/// and every track by its name, with its notes or hits as MIDI on steps
/// counted from 1.
pub fn song(d: &Document<Shard>) -> Json {
    song_showing(d, None)
}

/// `song`, with the track at `place` showing its pattern named `label`.
pub fn song_showing(d: &Document<Shard>, showing: Option<(usize, &str)>) -> Json {
    let plan = d.projection();
    let mut t = plan.tracker.clone();
    if let Some((place, label)) = showing {
        let tempo = t.tempo;
        if let Some(track) = t.tracks.get_mut(place) {
            let at = track
                .song
                .as_ref()
                .and_then(|s| s.patterns.iter().position(|p| p.label == label));
            if let Some(at) = at {
                track.show(at, tempo);
            }
        }
    }
    let t = &t;
    let names = track_names(t);
    let mut tracks: Vec<Json> = t
        .tracks
        .iter()
        .enumerate()
        .map(|(i, track)| match &track.drums {
            Some(kit) => {
                let mut hits = Vec::new();
                for step in 0..track.length as usize {
                    for lane in &kit.lanes {
                        let v = lane.hits.get(step).copied().unwrap_or(0);
                        if v == 0 {
                            continue;
                        }
                        let first = kit.lanes.iter().find(|l| l.kind == lane.kind);
                        let is_first = first.is_some_and(|f| std::ptr::eq(f, lane));
                        let mut hit = json!({ "step": step + 1, "drum": lane.kind, "velocity": v });
                        if lane.kind == "material" || !is_first {
                            hit["lane"] = json!(lane.label);
                        }
                        hits.push(hit);
                    }
                }
                let mut out = json!({
                    "name": names[i],
                    "kind": "drums",
                    "on": kit.on,
                    "length": track.length,
                    "hits": hits,
                });
                // Hits the grid can't tell whole (off a step, or on a step
                // twice over) are listed by where they fall.
                let rows: Vec<&[u8]> = kit.lanes.iter().map(|l| &l.hits[..]).collect();
                if !notes::hits_tell_all(&track.notes, &rows) {
                    let mut list = Vec::new();
                    for n in track.notes.iter().filter(|n| n.on && n.velocity > 0) {
                        let Some(lane) = n.lane.and_then(|l| kit.lanes.get(l)) else {
                            continue;
                        };
                        if n.start >= track.length * TICKS_PER_STEP {
                            continue;
                        }
                        let first = kit.lanes.iter().find(|l| l.kind == lane.kind);
                        let mut hit = json!({
                            "at": sixteenths(n.start + TICKS_PER_STEP),
                            "drum": lane.kind,
                            "velocity": n.velocity,
                        });
                        if lane.kind == "material" || !first.is_some_and(|f| std::ptr::eq(f, lane))
                        {
                            hit["lane"] = json!(lane.label);
                        }
                        list.push(hit);
                    }
                    out["notes"] = json!(list);
                }
                out
            }
            None => {
                let (root, _) = root_of(d, plan.track_patches.get(i).copied().flatten());
                let on_steps: Vec<Json> = track
                    .steps
                    .iter()
                    .take(track.length as usize)
                    .enumerate()
                    .filter(|(_, s)| s.on)
                    .map(|(step, s)| {
                        json!({
                            "step": step + 1,
                            "note": root + i32::from(s.pitch),
                            "velocity": s.velocity,
                            "hold": s.hold,
                        })
                    })
                    .collect();
                let mut out = json!({
                    "name": names[i],
                    "kind": "melody",
                    "length": track.length,
                    "root": root,
                    "steps": on_steps,
                });
                // A line the steps can't tell whole (a note held past 16
                // sixteenths, or between steps) is listed note by note, with
                // where each starts and how long it lasts, exactly. Send it
                // back as `notes` and it is written as it is.
                if !notes::steps_tell_all(&track.notes, &track.steps, t.tempo) {
                    let list: Vec<Json> = track
                        .notes
                        .iter()
                        .filter(|n| {
                            n.lane.is_none() && n.on && n.start < track.length * TICKS_PER_STEP
                        })
                        .map(|n| {
                            json!({
                                "at": sixteenths(n.start + TICKS_PER_STEP),
                                "note": root + i32::from(n.pitch),
                                "velocity": n.velocity,
                                "length": sixteenths(n.length),
                            })
                        })
                        .collect();
                    out["notes"] = json!(list);
                }
                out
            }
        })
        .collect();
    // Its patterns by name, its clips by bar, counted from 1, and which
    // pattern the steps or hits above are.
    for (json, track) in tracks.iter_mut().zip(&t.tracks) {
        let Some(song) = &track.song else { continue };
        let mut patterns: Vec<&crate::tracker::PatternPlan> = song.patterns.iter().collect();
        patterns.sort_by_key(|p| (p.label.len(), &p.label));
        json["patterns"] = patterns
            .iter()
            .map(|p| json!({ "name": p.label, "steps": p.length / TICKS_PER_STEP }))
            .collect();
        json["clips"] = song
            .clips
            .iter()
            .map(|c| {
                json!({
                    "pattern": song.patterns[c.pattern].label,
                    "bar": c.start / BAR_TICKS + 1,
                    "bars": c.length / BAR_TICKS,
                })
            })
            .collect();
        if let Some(p) = song.patterns.iter().find(|p| p.node == track.shown) {
            json["showing"] = json!(p.label);
        }
    }
    // Only a track that has a name of its own says so.
    for (json, track) in tracks.iter_mut().zip(&t.tracks) {
        if !track.label.is_empty() {
            json["label"] = json!(track.label);
        }
    }
    json!({
        "tempo": t.tempo,
        "swing": swing_percent(t.swing),
        "tracks": tracks,
    })
}

fn arr_of(d: &Document<Shard>) -> Result<NodeId, String> {
    arrangement_node(d.tree())
        .map(|n| n.id())
        .ok_or_else(|| "the song has no arrangement".to_string())
}

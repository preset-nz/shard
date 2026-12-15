//! A pattern's notes read, and the steps and hits they show (epic 63, story 4).
//!
//! The tree holds notes; the webview, the engine's step words and the agent
//! still speak steps and a grid. These are the two directions between them:
//! `steps_view` and `hits_view` read a track's grid out of its notes, and
//! `ShardEdit::write_track` (`mod.rs`) writes only the notes a grid edit
//! changed, so every other note keeps its exact start and length.
//!
//! A note belongs to step *k* when it starts within `REACH` ticks of
//! *k* × 240. The step shows the earliest note in reach (the lowest pitch on
//! a tie). A note beyond every step's reach isn't shown, and isn't touched.

use rhizome_core::{Node, NodeId, Value};
use shard_dsp::schedule::{ticks_nudge, REACH, TICKS_PER_STEP};
use shard_dsp::steps::{HOLD_MAX, STEPS};

use super::{
    NOTE, NOTE_LANE, NOTE_LENGTH, NOTE_ON, NOTE_PITCH, NOTE_START, NOTE_VELOCITY, PATTERN,
};
use crate::tracker::Step;

/// One `note` node, as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteRec {
    pub node: NodeId,
    pub start: u32,
    pub length: u32,
    pub pitch: i8,
    pub velocity: u8,
    pub on: bool,
    /// The lane node a hit is on; none on a melody note, or one whose lane
    /// has gone.
    pub lane: Option<NodeId>,
}

/// A track's pattern node, if it has one.
pub fn pattern_of<'t>(track: Node<'t>) -> Option<Node<'t>> {
    track.children().find(|c| c.type_name() == PATTERN)
}

fn int(n: &Node<'_>, key: &str, default: i64) -> i64 {
    match n.value(key) {
        Some(Value::Int(v)) => v,
        _ => default,
    }
}

/// Every note of `pattern`, sorted by start and then by pitch, so reading
/// the same tree always gives the same order.
pub fn read_notes(pattern: Node<'_>) -> Vec<NoteRec> {
    let mut notes: Vec<NoteRec> = pattern
        .children()
        .filter(|c| c.type_name() == NOTE)
        .map(|n| NoteRec {
            node: n.id(),
            start: int(&n, NOTE_START, 0).max(0) as u32,
            length: int(&n, NOTE_LENGTH, 0).max(0) as u32,
            pitch: int(&n, NOTE_PITCH, 0) as i8,
            velocity: int(&n, NOTE_VELOCITY, i64::from(shard_dsp::steps::VELOCITY_MAX)) as u8,
            on: n.value(NOTE_ON) != Some(Value::Bool(false)),
            lane: n.resolve(NOTE_LANE).map(|l| l.id()),
        })
        .collect();
    notes.sort_by_key(|n| (n.start, n.pitch, n.node));
    notes
}

/// The step a note start is in reach of, if any.
pub fn step_in_reach(start: u32) -> Option<usize> {
    let k = (start + TICKS_PER_STEP / 2) / TICKS_PER_STEP;
    let k = k as usize;
    (k < STEPS && start.abs_diff(k as u32 * TICKS_PER_STEP) <= REACH).then_some(k)
}

/// For each step, the index in `notes` of the note it shows among those
/// `keep` takes: the earliest in reach, the lowest pitch on a tie.
pub fn chosen(notes: &[NoteRec], keep: impl Fn(&NoteRec) -> bool) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = vec![None; STEPS];
    for (i, n) in notes.iter().enumerate() {
        if !keep(n) {
            continue;
        }
        let Some(k) = step_in_reach(n.start) else {
            continue;
        };
        let better = out[k].is_none_or(|j| {
            let o = &notes[j];
            (n.start, n.pitch) < (o.start, o.pitch)
        });
        if better {
            out[k] = Some(i);
        }
    }
    out
}

/// A held length in ticks as a step's hold, in sixteenths: rounded, held to
/// `HOLD_MAX`, and zero stays zero.
pub fn hold_of(length: u32) -> u8 {
    let h = (length as f32 / TICKS_PER_STEP as f32).round();
    h.min(f32::from(HOLD_MAX)) as u8
}

/// A note as step `k` shows it, at `tempo_bpm`.
pub fn step_of(n: &NoteRec, k: usize, tempo_bpm: f32) -> Step {
    Step {
        on: n.on,
        pitch: n.pitch,
        hold: hold_of(n.length),
        velocity: n.velocity,
        nudge: ticks_nudge(
            n.start as i32 - (k as u32 * TICKS_PER_STEP) as i32,
            tempo_bpm,
        ),
    }
}

/// A melody track's steps, read out of its notes: `STEPS` of them, a step no
/// note is in reach of left blank.
pub fn steps_view(notes: &[NoteRec], tempo_bpm: f32) -> Vec<Step> {
    chosen(notes, |n| n.lane.is_none())
        .iter()
        .enumerate()
        .map(|(k, c)| c.map_or_else(Step::default, |i| step_of(&notes[i], k, tempo_bpm)))
        .collect()
}

/// A drums lane's hits, read out of the notes that name it: a velocity for
/// each of `STEPS` steps, 0 where it doesn't hit.
pub fn hits_view(notes: &[NoteRec], lane: NodeId) -> Vec<u8> {
    chosen(notes, |n| n.lane == Some(lane))
        .iter()
        .map(|c| c.map_or(0, |i| notes[i].velocity))
        .collect()
}

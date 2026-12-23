//! A pattern's notes in the tree (epic 63).
//!
//! The pure side, the steps and hits a track's notes show and the merge of an
//! edit to them back, is `crate::notes`. This is the tree's: reading a
//! pattern's `note` nodes as `Note`s, and (`ShardEdit::write_track`, in
//! `mod.rs`) writing only the ones that changed. Also a track's patterns and
//! clips, and the loop region (epic 64).

use rhizome_core::{Node, NodeId, Value};

use super::{
    BAR_TICKS, CLIP, CLIP_LENGTH, CLIP_OFFSET, CLIP_PATTERN, CLIP_START, LOOP_END, LOOP_START,
    NOTE, NOTE_LANE, NOTE_LENGTH, NOTE_ON, NOTE_PITCH, NOTE_START, NOTE_VELOCITY, PATTERN,
    PATTERN_BARS_MAX, PATTERN_LENGTH, SONG_BARS_MAX, TIMELINE,
};
use crate::tracker::{Note, Track};
use shard_dsp::schedule::TICKS_PER_STEP;

/// A track's pattern nodes.
pub fn patterns_of<'t>(track: Node<'t>) -> Vec<Node<'t>> {
    track
        .children()
        .filter(|c| c.type_name() == PATTERN)
        .collect()
}

/// The pattern a track's steps and grid show: its first clip's, else its
/// first pattern, if it has one.
pub fn shown_pattern<'t>(track: Node<'t>) -> Option<Node<'t>> {
    let patterns = patterns_of(track);
    clips_of(track)
        .iter()
        .find_map(|c| patterns.iter().find(|p| Some(p.id()) == c.pattern))
        .or_else(|| patterns.first())
        .copied()
}

/// How long `pattern` is, in ticks: whole sixteenths, one at least and
/// `PATTERN_BARS_MAX` bars at most.
pub fn pattern_ticks(pattern: Node<'_>) -> u32 {
    let default = Track::default().length * TICKS_PER_STEP;
    let ticks = match pattern.value(PATTERN_LENGTH) {
        Some(Value::Int(n)) if n > 0 => n.min(i64::from(PATTERN_BARS_MAX * BAR_TICKS)) as u32,
        _ => default,
    };
    (ticks / TICKS_PER_STEP).max(1) * TICKS_PER_STEP
}

/// A clip node, read.
#[derive(Clone, Copy, Debug)]
pub struct ClipNode {
    pub node: NodeId,
    pub start: u32,
    pub length: u32,
    pub offset: u32,
    /// The pattern it names, one of its own track's; none, it is silent.
    pub pattern: Option<NodeId>,
}

/// A track's clips, by start and then id (their order isn't in the tree).
pub fn clips_of(track: Node<'_>) -> Vec<ClipNode> {
    let patterns = patterns_of(track);
    let song = i64::from(SONG_BARS_MAX * BAR_TICKS);
    let mut clips: Vec<ClipNode> = track
        .children()
        .filter(|c| c.type_name() == CLIP)
        .map(|c| ClipNode {
            node: c.id(),
            start: int(&c, CLIP_START, 0).clamp(0, song) as u32,
            length: int(&c, CLIP_LENGTH, i64::from(BAR_TICKS)).clamp(0, song) as u32,
            offset: int(&c, CLIP_OFFSET, 0).clamp(0, song) as u32,
            pattern: c
                .resolve(CLIP_PATTERN)
                .map(|p| p.id())
                .filter(|id| patterns.iter().any(|p| p.id() == *id)),
        })
        .collect();
    clips.sort_by_key(|c| (c.start, c.node));
    clips
}

/// The arrangement's loop region, in ticks; none without a timeline, or when
/// its end isn't after its start.
pub fn region_of(arr: Node<'_>) -> Option<(u32, u32)> {
    let t = arr.children().find(|c| c.type_name() == TIMELINE)?;
    let song = i64::from(SONG_BARS_MAX * BAR_TICKS);
    let from = int(&t, LOOP_START, 0).clamp(0, song) as u32;
    let to = int(&t, LOOP_END, i64::from(BAR_TICKS)).clamp(0, song) as u32;
    (to > from).then_some((from, to))
}

fn int(n: &Node<'_>, key: &str, default: i64) -> i64 {
    match n.value(key) {
        Some(Value::Int(v)) => v,
        _ => default,
    }
}

/// Every note of `pattern`, sorted by start and then by pitch, so reading
/// the same tree always gives the same order. A hit's lane is its place in
/// `lanes`, the drums track's lane nodes in order; a note whose lane is none
/// of them (or has gone) has none.
pub fn read_notes(pattern: Node<'_>, lanes: &[NodeId]) -> Vec<Note> {
    let mut notes: Vec<(NodeId, Note)> = pattern
        .children()
        .filter(|c| c.type_name() == NOTE)
        .map(|n| {
            (
                n.id(),
                Note {
                    node: Some(n.id()),
                    start: int(&n, NOTE_START, 0).max(0) as u32,
                    length: int(&n, NOTE_LENGTH, 0).max(0) as u32,
                    pitch: int(&n, NOTE_PITCH, 0) as i8,
                    velocity: int(&n, NOTE_VELOCITY, i64::from(shard_dsp::steps::VELOCITY_MAX))
                        as u8,
                    on: n.value(NOTE_ON) != Some(Value::Bool(false)),
                    lane: n
                        .resolve(NOTE_LANE)
                        .and_then(|l| lanes.iter().position(|x| *x == l.id())),
                },
            )
        })
        .collect();
    notes.sort_by_key(|(id, n)| (crate::notes::order_key(n), *id));
    notes.into_iter().map(|(_, n)| n).collect()
}

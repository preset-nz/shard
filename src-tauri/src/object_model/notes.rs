//! A pattern's notes in the tree (epic 63).
//!
//! The pure side, the steps and hits a track's notes show and the merge of an
//! edit to them back, is `crate::notes`. This is the tree's: reading a
//! pattern's `note` nodes as `Note`s, and (`ShardEdit::write_track`, in
//! `mod.rs`) writing only the ones that changed.

use rhizome_core::{Node, NodeId, Value};

use super::{
    NOTE, NOTE_LANE, NOTE_LENGTH, NOTE_ON, NOTE_PITCH, NOTE_START, NOTE_VELOCITY, PATTERN,
};
use crate::tracker::Note;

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

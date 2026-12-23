//! Edits to the clips on the timeline (epic 64, story 4).
//!
//! Pure: nothing here knows a session, the engine or the window. `apply` makes
//! one `ClipEdit` inside an edit the caller has open, so each is one undo step,
//! and `Session::edit_clips` is the caller.
//!
//! **Three rules hold after every edit.**
//! - No two of a track's clips overlap: a clip put down replaces what it
//!   covers, trimming, splitting or removing what was there (guess 5).
//! - A pattern whose last clip goes, goes with it, and a track with no clips
//!   keeps no patterns (guess 12).
//! - A pattern made longer keeps everything looping (guess 6, `grow`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rhizome_core::{Edit, NodeId, Ref, Value};
use serde::{Deserialize, Serialize};

use crate::modulation::valid_name;
use crate::object_model::notes::{self, ClipNode};
use crate::object_model::{
    ShardEdit, BAR_TICKS, CLIP, CLIP_LENGTH, CLIP_OFFSET, CLIP_PATTERN, CLIP_START, LANES,
    LOOP_END, LOOP_START, PATTERN, PATTERN_BARS_MAX, PATTERN_LABEL, PATTERN_LENGTH, SONG_BARS_MAX,
    TIMELINE, TRACK, TRACKS,
};
use crate::tracker::PatternPlan;

/// The furthest a clip or the loop reaches, in ticks.
const SONG_END: u32 = SONG_BARS_MAX * BAR_TICKS;

/// One edit to the timeline, as the webview sends it: ticks, tracks by place,
/// clips and patterns by runtime id. `Id` is the node's id once the session
/// has looked it up (`try_map`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ClipEdit<Id = u64> {
    /// A new empty pattern and its clip.
    Add {
        track: usize,
        start: u32,
        length: u32,
    },
    /// To `start` on track `track`. To another melody track, its pattern is
    /// copied there (guess 13).
    Move {
        clip: Id,
        track: usize,
        start: u32,
    },
    /// New edges. The notes stay where they were in the song.
    Resize {
        clip: Id,
        start: u32,
        length: u32,
    },
    /// A linked clip: right after it on its own track, unless told where.
    Duplicate {
        clip: Id,
        #[serde(default)]
        track: Option<usize>,
        #[serde(default)]
        start: Option<u32>,
    },
    /// The clip gets its own copy of the pattern.
    MakeUnique {
        clip: Id,
    },
    Delete {
        clip: Id,
    },
    /// The clip plays `pattern`, one of its track's; none, a new empty one.
    ChangePattern {
        clip: Id,
        #[serde(default)]
        pattern: Option<Id>,
    },
    Rename {
        pattern: Id,
        label: String,
    },
    /// The loop region.
    SetLoop {
        start: u32,
        end: u32,
    },
}

/// What an id in a `ClipEdit` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Clip,
    Pattern,
}

impl<Id: Copy> ClipEdit<Id> {
    /// What Undo calls it.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Add { .. } => "Add Clip",
            Self::Move { .. } => "Move Clip",
            Self::Resize { .. } => "Resize Clip",
            Self::Duplicate { .. } => "Duplicate Clip",
            Self::MakeUnique { .. } => "Make Unique",
            Self::Delete { .. } => "Delete Clip",
            Self::ChangePattern { .. } => "Change Pattern",
            Self::Rename { .. } => "Rename Pattern",
            Self::SetLoop { .. } => "Set Loop",
        }
    }

    /// The same edit with every id looked up by `f`.
    pub fn try_map<T>(
        &self,
        f: impl Fn(Named, Id) -> Result<T, String>,
    ) -> Result<ClipEdit<T>, String> {
        let clip = |id| f(Named::Clip, id);
        Ok(match *self {
            Self::Add {
                track,
                start,
                length,
            } => ClipEdit::Add {
                track,
                start,
                length,
            },
            Self::Move {
                clip: c,
                track,
                start,
            } => ClipEdit::Move {
                clip: clip(c)?,
                track,
                start,
            },
            Self::Resize {
                clip: c,
                start,
                length,
            } => ClipEdit::Resize {
                clip: clip(c)?,
                start,
                length,
            },
            Self::Duplicate {
                clip: c,
                track,
                start,
            } => ClipEdit::Duplicate {
                clip: clip(c)?,
                track,
                start,
            },
            Self::MakeUnique { clip: c } => ClipEdit::MakeUnique { clip: clip(c)? },
            Self::Delete { clip: c } => ClipEdit::Delete { clip: clip(c)? },
            Self::ChangePattern { clip: c, pattern } => ClipEdit::ChangePattern {
                clip: clip(c)?,
                pattern: pattern.map(|p| f(Named::Pattern, p)).transpose()?,
            },
            Self::Rename { pattern, ref label } => ClipEdit::Rename {
                pattern: f(Named::Pattern, pattern)?,
                label: label.clone(),
            },
            Self::SetLoop { start, end } => ClipEdit::SetLoop { start, end },
        })
    }
}

/// The timeline as the webview reads it: clips and pattern names, no notes
/// (those are `PatternNotes`, read one pattern at a time). Times in ticks.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Timeline {
    pub loop_start: u32,
    pub loop_end: u32,
    /// The selected clip, if one is.
    pub selected: Option<u64>,
    /// In the tracks' order.
    pub tracks: Vec<TimelineTrack>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimelineTrack {
    /// Whether its clips draw their notes, rather than only a name.
    pub preview: bool,
    pub patterns: Vec<TimelinePattern>,
    /// By start.
    pub clips: Vec<TimelineClip>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimelinePattern {
    pub id: u64,
    pub label: String,
    pub length: u32,
    /// Changes when what `PatternNotes` answers does, so the window reads the
    /// notes again only then. Zero on a track that draws none.
    pub rev: u32,
}

/// A melody pattern as the roll draws and edits it (story k).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RollNotes {
    /// The pattern's length in ticks.
    pub length: u32,
    /// The notes that are on and start inside it, in start order.
    pub notes: Vec<RollNote>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RollNote {
    /// What an edit names it by. It holds until the note is removed.
    pub id: u64,
    pub start: u32,
    /// Zero is the patch's own Hold.
    pub length: u32,
    pub pitch: i8,
    pub velocity: u8,
}

/// What a pattern's clips draw: the notes that play, in start order.
#[derive(Debug, Clone, PartialEq, Hash, Serialize)]
pub struct PatternNotes {
    /// Whether they are hits, a row a lane, rather than pitches.
    pub drums: bool,
    /// How many lanes the kit has; zero on a melody track.
    pub lanes: u8,
    /// The pattern's length in ticks.
    pub length: u32,
    /// Start, length, pitch and lane. A length of zero is the patch's own
    /// Hold, or a hit playing out.
    pub notes: Vec<(u32, u32, i8, u8)>,
}

impl PatternNotes {
    /// The pattern's notes that are on and start inside it, of a kit with
    /// `lanes` lanes, or of a melody track with none. A hit on no lane of the
    /// kit plays nothing and is left out.
    pub fn of(pattern: &PatternPlan, lanes: Option<usize>) -> Self {
        let notes = pattern
            .notes
            .iter()
            .filter(|n| n.on && n.start < pattern.length)
            .filter_map(|n| match lanes {
                Some(count) => {
                    let lane = n.lane.filter(|l| *l < count)?;
                    Some((n.start, n.length, 0, lane as u8))
                }
                None => Some((n.start, n.length, n.pitch, 0)),
            })
            .collect();
        Self {
            drums: lanes.is_some(),
            lanes: lanes.unwrap_or(0) as u8,
            length: pattern.length,
            notes,
        }
    }

    /// A number for what this holds. The same notes give the same number on
    /// every run.
    pub fn revision(&self) -> u32 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish() as u32
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimelineClip {
    pub id: u64,
    /// Naming none, the clip is silent.
    pub pattern: Option<u64>,
    pub start: u32,
    pub length: u32,
    pub offset: u32,
}

/// What putting a clip over `new` does to one that holds `held`, both as
/// start and end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    Apart,
    Covered,
    /// It now ends here.
    EndsAt(u32),
    /// It now starts here.
    StartsAt(u32),
    /// The new one lands in its middle: it ends at the first, and another of
    /// it starts at the second.
    Split(u32, u32),
}

pub fn cut(held: (u32, u32), new: (u32, u32)) -> Cut {
    let ((from, to), (start, end)) = (held, new);
    if to <= start || from >= end {
        Cut::Apart
    } else if from >= start && to <= end {
        Cut::Covered
    } else if from < start && to > end {
        Cut::Split(start, end)
    } else if from < start {
        Cut::EndsAt(start)
    } else {
        Cut::StartsAt(end)
    }
}

/// `Ok` with the node a new or moved clip became, for the session to select;
/// `Err` with why the edit is refused, before anything is written.
pub type Applied = Result<Option<NodeId>, String>;

/// Makes `edit` on the arrangement `arr`, in the open edit. Writes nothing
/// when it changes nothing.
pub fn apply(
    tx: &mut Edit<'_>,
    arr: NodeId,
    edit: &ClipEdit<NodeId>,
) -> rhizome_core::Result<Applied> {
    if let Err(why) = check(tx, arr, edit) {
        return Ok(Err(why));
    }
    let done = match *edit {
        ClipEdit::Add {
            track,
            start,
            length,
        } => {
            let Some(track) = track_at(tx, arr, track) else {
                return Ok(Ok(None));
            };
            carve(tx, track, (start, start + length), None)?.prune(tx, track)?;
            let pattern = new_pattern(tx, track, length.min(PATTERN_BARS_MAX * BAR_TICKS))?;
            Some(new_clip(tx, track, start, length, 0, Some(pattern))?)
        }
        ClipEdit::Move { clip, track, start } => {
            let (Some((from, c)), Some(to)) = (find(tx, clip), track_at(tx, arr, track)) else {
                return Ok(Ok(None));
            };
            if to == from {
                if start == c.start {
                    return Ok(Ok(None));
                }
                let cut = carve(tx, to, (start, start + c.length), Some(clip))?;
                tx.put(clip, CLIP_START, int(start))?;
                cut.prune(tx, to)?;
                Some(clip)
            } else {
                let pattern = c.pattern.map(|p| copy_pattern(tx, p, to)).transpose()?;
                let cut = carve(tx, to, (start, start + c.length), None)?;
                let moved = new_clip(tx, to, start, c.length, c.offset, pattern)?;
                cut.prune(tx, to)?;
                tx.remove(clip)?;
                Pruned(c.pattern.into_iter().collect()).prune(tx, from)?;
                Some(moved)
            }
        }
        ClipEdit::Resize {
            clip,
            start,
            length,
        } => {
            let Some((track, c)) = find(tx, clip) else {
                return Ok(Ok(None));
            };
            if (start, length) == (c.start, c.length) {
                return Ok(Ok(None));
            }
            let offset = shifted(tx, &c, i64::from(start) - i64::from(c.start));
            let cut = carve(tx, track, (start, start + length), Some(clip))?;
            tx.put(clip, CLIP_START, int(start))?;
            tx.put(clip, CLIP_LENGTH, int(length))?;
            tx.put(clip, CLIP_OFFSET, int(offset))?;
            cut.prune(tx, track)?;
            None
        }
        ClipEdit::Duplicate { clip, track, start } => {
            let Some((from, c)) = find(tx, clip) else {
                return Ok(Ok(None));
            };
            let to = track.and_then(|t| track_at(tx, arr, t)).unwrap_or(from);
            let start = start.unwrap_or(c.start + c.length);
            if to == from && start == c.start {
                return Ok(Ok(None));
            }
            let pattern = match c.pattern {
                Some(p) if to != from => Some(copy_pattern(tx, p, to)?),
                p => p,
            };
            let cut = carve(tx, to, (start, start + c.length), None)?;
            let made = new_clip(tx, to, start, c.length, c.offset, pattern)?;
            cut.prune(tx, to)?;
            Some(made)
        }
        ClipEdit::MakeUnique { clip } => {
            let Some((track, c)) = find(tx, clip) else {
                return Ok(Ok(None));
            };
            let Some(pattern) = c.pattern else {
                return Ok(Ok(None));
            };
            let linked = clips(tx, track)
                .iter()
                .filter(|c| c.pattern == Some(pattern))
                .count();
            if linked > 1 {
                let own = copy_pattern(tx, pattern, track)?;
                tx.set_ref(clip, CLIP_PATTERN, Ref::here(own))?;
            }
            None
        }
        ClipEdit::Delete { clip } => {
            let Some((track, c)) = find(tx, clip) else {
                return Ok(Ok(None));
            };
            tx.remove(clip)?;
            Pruned(c.pattern.into_iter().collect()).prune(tx, track)?;
            None
        }
        ClipEdit::ChangePattern { clip, pattern } => {
            let Some((track, c)) = find(tx, clip) else {
                return Ok(Ok(None));
            };
            if pattern.is_some() && pattern == c.pattern {
                return Ok(Ok(None));
            }
            let pattern = match pattern {
                Some(p) => p,
                None => {
                    let ticks = c
                        .pattern
                        .and_then(|p| ticks_of(tx, p))
                        .unwrap_or(c.length.min(PATTERN_BARS_MAX * BAR_TICKS));
                    new_pattern(tx, track, ticks)?
                }
            };
            let offset = c.offset % ticks_of(tx, pattern).unwrap_or(BAR_TICKS);
            tx.set_ref(clip, CLIP_PATTERN, Ref::here(pattern))?;
            tx.put(clip, CLIP_OFFSET, int(offset))?;
            Pruned(c.pattern.into_iter().collect()).prune(tx, track)?;
            None
        }
        ClipEdit::Rename { pattern, ref label } => {
            if let Ok(label) = valid_name(label, "a pattern") {
                tx.put(pattern, PATTERN_LABEL, Value::Text(label))?;
            }
            None
        }
        ClipEdit::SetLoop { start, end } => {
            if notes_region(tx, arr) != Some((start, end)) {
                let timeline = timeline(tx, arr)?;
                tx.put(timeline, LOOP_START, int(start))?;
                tx.put(timeline, LOOP_END, int(end))?;
            }
            None
        }
    };
    Ok(Ok(done))
}

/// Why `edit` can't be made, if it can't.
fn check(tx: &Edit<'_>, arr: NodeId, edit: &ClipEdit<NodeId>) -> Result<(), String> {
    let track = |place: usize| {
        track_at(tx, arr, place).ok_or_else(|| format!("there is no track {}", place + 1))
    };
    let clip = |id| find(tx, id).ok_or_else(|| "there is no such clip".to_string());
    let melody = |id| tx.at(id).is_some_and(|t| t.type_name() == TRACK);
    let across = |from: NodeId, to: NodeId| {
        if from == to || (melody(from) && melody(to)) {
            Ok(())
        } else {
            Err("a clip goes to another melody track only".to_string())
        }
    };
    match *edit {
        ClipEdit::Add {
            track: t,
            start,
            length,
        } => {
            track(t)?;
            span(start, length)
        }
        ClipEdit::Move {
            clip: c,
            track: t,
            start,
        } => {
            let (from, held) = clip(c)?;
            across(from, track(t)?)?;
            span(start, held.length)
        }
        ClipEdit::Resize {
            clip: c,
            start,
            length,
        } => {
            clip(c)?;
            span(start, length)
        }
        ClipEdit::Duplicate {
            clip: c,
            track: t,
            start,
        } => {
            let (from, held) = clip(c)?;
            if let Some(t) = t {
                across(from, track(t)?)?;
            }
            span(start.unwrap_or(held.start + held.length), held.length)
        }
        ClipEdit::MakeUnique { clip: c } | ClipEdit::Delete { clip: c } => clip(c).map(|_| ()),
        ClipEdit::ChangePattern { clip: c, pattern } => {
            let (on, _) = clip(c)?;
            match pattern {
                Some(p) if parent_of(tx, p, PATTERN) != Some(on) => {
                    Err("a clip plays a pattern of its own track".into())
                }
                _ => Ok(()),
            }
        }
        ClipEdit::Rename { pattern, ref label } => {
            let on = parent_of(tx, pattern, PATTERN).ok_or("there is no such pattern")?;
            let label = valid_name(label, "a pattern")?;
            if label.eq_ignore_ascii_case("new") {
                return Err("\"new\" asks for a new pattern, so it can't name one".into());
            }
            let taken = tx.at(on).map(notes::patterns_of).unwrap_or_default();
            if taken.iter().any(|p| {
                p.id() != pattern && label_of(p.value(PATTERN_LABEL)).eq_ignore_ascii_case(&label)
            }) {
                return Err(format!("the track already has a pattern \"{label}\""));
            }
            Ok(())
        }
        ClipEdit::SetLoop { start, end } => span(start, end.saturating_sub(start)),
    }
}

/// Whole bars, one at least, inside the song.
fn span(start: u32, length: u32) -> Result<(), String> {
    if !start.is_multiple_of(BAR_TICKS) || !length.is_multiple_of(BAR_TICKS) || length == 0 {
        Err("clips and the loop start and end on whole bars".into())
    } else if start.checked_add(length).is_none_or(|end| end > SONG_END) {
        Err(format!("a song is at most {SONG_BARS_MAX} bars"))
    } else {
        Ok(())
    }
}

/// The patterns that lost a clip.
struct Pruned(Vec<NodeId>);

impl Pruned {
    /// Removes the ones no clip of `track` names any more, and every pattern
    /// of a track left with no clip.
    fn prune(mut self, tx: &mut Edit<'_>, track: NodeId) -> rhizome_core::Result<()> {
        let left = clips(tx, track);
        if left.is_empty() {
            self.0 = tx
                .at(track)
                .map(|t| notes::patterns_of(t).iter().map(|p| p.id()).collect())
                .unwrap_or_default();
        }
        self.0.sort_unstable();
        self.0.dedup();
        for pattern in self.0 {
            let held = left.iter().any(|c| c.pattern == Some(pattern));
            if !held && tx.at(pattern).is_some() {
                tx.remove(pattern)?;
            }
        }
        Ok(())
    }
}

/// Makes room for a clip over `span` on `track`, leaving `keep` alone, and
/// answers the patterns that lost a clip, to prune once the new one is down.
fn carve(
    tx: &mut Edit<'_>,
    track: NodeId,
    span: (u32, u32),
    keep: Option<NodeId>,
) -> rhizome_core::Result<Pruned> {
    let mut lost = Vec::new();
    for c in clips(tx, track) {
        if Some(c.node) == keep {
            continue;
        }
        let end = c.start + c.length;
        match cut((c.start, end), span) {
            Cut::Apart => {}
            Cut::Covered => {
                tx.remove(c.node)?;
                lost.extend(c.pattern);
            }
            Cut::EndsAt(at) => tx.put(c.node, CLIP_LENGTH, int(at - c.start))?,
            Cut::StartsAt(at) => {
                let offset = shifted(tx, &c, i64::from(at - c.start));
                tx.put(c.node, CLIP_START, int(at))?;
                tx.put(c.node, CLIP_LENGTH, int(end - at))?;
                tx.put(c.node, CLIP_OFFSET, int(offset))?;
            }
            Cut::Split(to, from) => {
                let offset = shifted(tx, &c, i64::from(from - c.start));
                new_clip(tx, track, from, end - from, offset, c.pattern)?;
                tx.put(c.node, CLIP_LENGTH, int(to - c.start))?;
            }
        }
    }
    Ok(Pruned(lost))
}

/// `clip`'s offset once its start has moved `by` ticks, so its notes stay
/// where they were in the song.
fn shifted(tx: &Edit<'_>, clip: &ClipNode, by: i64) -> u32 {
    let Some(len) = clip.pattern.and_then(|p| ticks_of(tx, p)) else {
        return clip.offset;
    };
    (i64::from(clip.offset) + by).rem_euclid(i64::from(len)) as u32
}

/// `pattern` went from `old` ticks to `new`: its clips on `track` that held it
/// once through, or spanned the loop region, grow to hold it, where no other
/// clip is in the way. When that passes the region's end, the region and every
/// clip that ended there grow too (guess 6).
pub fn grow(
    tx: &mut Edit<'_>,
    track: NodeId,
    pattern: NodeId,
    old: u32,
    new: u32,
) -> rhizome_core::Result<()> {
    let bars = |ticks: u32| ticks.div_ceil(BAR_TICKS) * BAR_TICKS;
    let (from, to) = loop_region(tx, track);
    let held = clips(tx, track);
    let mut reach = 0;
    for c in &held {
        let end = c.start + c.length;
        let whole = c.start == from && end == to;
        if c.pattern != Some(pattern) || c.length >= new || !(c.length == bars(old) || whole) {
            continue;
        }
        let grown = c.start + bars(new);
        if held.iter().any(|o| o.start >= end && o.start < grown) {
            continue;
        }
        tx.put(c.node, CLIP_LENGTH, int(grown - c.start))?;
        reach = reach.max(grown);
    }
    if reach <= to {
        return Ok(());
    }
    let Some(arr) = tx.at(track).and_then(|t| t.parent()).map(|a| a.id()) else {
        return Ok(());
    };
    let timeline = timeline(tx, arr)?;
    tx.put(timeline, LOOP_END, int(reach))?;
    let mut stretch = Vec::new();
    for t in tx.at(arr).map(|a| a.order(TRACKS)).unwrap_or_default() {
        let clips = notes::clips_of(t);
        for c in &clips {
            let end = c.start + c.length;
            if end == to && !clips.iter().any(|o| o.start >= end && o.start < reach) {
                stretch.push((c.node, reach - c.start));
            }
        }
    }
    for (clip, length) in stretch {
        tx.put(clip, CLIP_LENGTH, int(length))?;
    }
    Ok(())
}

/// The loop region of `track`'s arrangement, in ticks: the timeline's, a bar
/// at the start while there is none.
pub fn loop_region(tx: &Edit<'_>, track: NodeId) -> (u32, u32) {
    tx.at(track)
        .and_then(|t| t.parent())
        .and_then(notes::region_of)
        .unwrap_or((0, BAR_TICKS))
}

fn notes_region(tx: &Edit<'_>, arr: NodeId) -> Option<(u32, u32)> {
    tx.at(arr).and_then(notes::region_of)
}

/// The arrangement's timeline node, made when it has none.
fn timeline(tx: &mut Edit<'_>, arr: NodeId) -> rhizome_core::Result<NodeId> {
    match tx.at(arr).and_then(|a| a.child(TIMELINE)) {
        Some(t) => Ok(t.id()),
        None => tx.add(arr, TIMELINE, TIMELINE),
    }
}

/// A clip on `track`, naming `pattern`.
pub fn new_clip(
    tx: &mut Edit<'_>,
    track: NodeId,
    start: u32,
    length: u32,
    offset: u32,
    pattern: Option<NodeId>,
) -> rhizome_core::Result<NodeId> {
    let clip = tx.add_unique(track, CLIP, CLIP)?;
    tx.put(clip, CLIP_START, int(start))?;
    tx.put(clip, CLIP_LENGTH, int(length))?;
    tx.put(clip, CLIP_OFFSET, int(offset))?;
    if let Some(p) = pattern {
        tx.set_ref(clip, CLIP_PATTERN, Ref::here(p))?;
    }
    Ok(clip)
}

/// An empty pattern on `track`, `ticks` long, under the next free letter.
fn new_pattern(tx: &mut Edit<'_>, track: NodeId, ticks: u32) -> rhizome_core::Result<NodeId> {
    let label = next_label(tx, track);
    let pattern = tx.add_unique(track, PATTERN, PATTERN)?;
    tx.put(pattern, PATTERN_LABEL, Value::Text(label))?;
    tx.put(pattern, PATTERN_LENGTH, int(ticks))?;
    Ok(pattern)
}

/// `pattern` and its notes, copied onto `track` under its next free letter.
/// A hit keeps naming its lane, so a drums pattern copies within its track.
fn copy_pattern(tx: &mut Edit<'_>, pattern: NodeId, track: NodeId) -> rhizome_core::Result<NodeId> {
    let label = next_label(tx, track);
    let copy = tx.copy(pattern, track)?;
    // A paste also lists what it made in every order of its new parent, and a
    // drums track's order is its lanes'.
    let listed: Vec<NodeId> = tx
        .at(track)
        .map(|t| t.order(LANES).iter().map(|n| n.id()).collect())
        .unwrap_or_default();
    if listed.contains(&copy) {
        tx.set_order(track, LANES, listed.into_iter().filter(|&n| n != copy))?;
    }
    tx.put(copy, PATTERN_LABEL, Value::Text(label))?;
    Ok(copy)
}

/// The first of A … Z, AA, AB … no pattern of `track` has.
fn next_label(tx: &Edit<'_>, track: NodeId) -> String {
    let taken: Vec<String> = tx
        .at(track)
        .map(|t| {
            notes::patterns_of(t)
                .iter()
                .map(|p| label_of(p.value(PATTERN_LABEL)).to_ascii_uppercase())
                .collect()
        })
        .unwrap_or_default();
    (0..)
        .map(letters)
        .find(|l| !taken.contains(l))
        .unwrap_or_default()
}

/// 0 is A, 25 Z, 26 AA.
fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        match (n / 26).checked_sub(1) {
            Some(next) => n = next,
            None => break,
        }
    }
    out.iter().rev().map(|&b| char::from(b)).collect()
}

fn label_of(value: Option<Value>) -> String {
    match value {
        Some(Value::Text(s)) => s,
        _ => String::new(),
    }
}

fn track_at(tx: &Edit<'_>, arr: NodeId, place: usize) -> Option<NodeId> {
    tx.at(arr)?.order(TRACKS).get(place).map(|t| t.id())
}

fn clips(tx: &Edit<'_>, track: NodeId) -> Vec<ClipNode> {
    tx.at(track).map(notes::clips_of).unwrap_or_default()
}

/// The track of node `id`, if it is a `kind`.
fn parent_of(tx: &Edit<'_>, id: NodeId, kind: &str) -> Option<NodeId> {
    let node = tx.at(id).filter(|n| n.type_name() == kind)?;
    node.parent().map(|t| t.id())
}

/// Clip `id` and its track.
fn find(tx: &Edit<'_>, id: NodeId) -> Option<(NodeId, ClipNode)> {
    let track = parent_of(tx, id, CLIP)?;
    let clip = clips(tx, track).into_iter().find(|c| c.node == id)?;
    Some((track, clip))
}

fn ticks_of(tx: &Edit<'_>, pattern: NodeId) -> Option<u32> {
    tx.at(pattern).map(notes::pattern_ticks)
}

fn int(n: u32) -> Value {
    Value::Int(n.into())
}

#[cfg(test)]
#[path = "clips_tests.rs"]
mod tests;

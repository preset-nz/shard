//! A track's notes, and the steps and hits they show (epic 63, story 5).
//!
//! The notes are the truth: `Track::notes` is what a track holds, what the
//! tree stores and what the engine's schedule is built from. The webview, the
//! agent and the whole-pattern edits still speak steps and a grid, so a
//! track's `steps` and each lane's `hits` are a *view* of its notes, and a
//! change to the view is merged back into them (`apply_steps`, `apply_hits`),
//! touching only the notes a step or hit shows differently. Every other note
//! keeps its exact start and length: a note held 22 sixteenths, or off the
//! grid, survives any edit beside it.
//!
//! A note belongs to step *k* when it starts within `REACH` ticks of
//! *k* × 240. The step shows the earliest note in reach (the lowest pitch on
//! a tie). A note beyond every step's reach isn't shown, and isn't touched.
//!
//! Reading and writing the tree is `object_model::notes`.

use serde::Deserialize;
use shard_dsp::kit::HIT_MAX;
use shard_dsp::schedule::{nudge_ticks, ticks_nudge, Event, Schedule, REACH, TICKS_PER_STEP};
use shard_dsp::steps::{HOLD_MAX, PITCH_RANGE, STEPS, VELOCITY_MAX};

use crate::tracker::{Note, Step, BAR, LENGTH_MAX};

/// The step a note start is in reach of, if any, counted from the pattern's
/// start.
pub fn step_in_reach(start: u32) -> Option<usize> {
    let k = ((start + TICKS_PER_STEP / 2) / TICKS_PER_STEP) as usize;
    (start.abs_diff(k as u32 * TICKS_PER_STEP) <= REACH).then_some(k)
}

/// The step a note counts as being on for a whole-pattern edit: the one it
/// shows on, else the one it starts in.
pub fn owner(start: u32) -> usize {
    step_in_reach(start).unwrap_or((start / TICKS_PER_STEP) as usize)
}

/// A melody note, as opposed to a hit.
fn is_melody(n: &Note) -> bool {
    n.lane.is_none()
}

/// For each of the `STEPS` steps from `first`, the index in `notes` of the
/// note it shows among those `keep` takes: the earliest in reach, the lowest
/// pitch on a tie.
pub fn chosen(notes: &[Note], first: u32, keep: impl Fn(&Note) -> bool) -> Vec<Option<usize>> {
    let first = first as usize;
    let mut out: Vec<Option<usize>> = vec![None; STEPS];
    for (i, n) in notes.iter().enumerate() {
        if !keep(n) {
            continue;
        }
        let Some(k) = step_in_reach(n.start)
            .and_then(|k| k.checked_sub(first))
            .filter(|k| *k < STEPS)
        else {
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
pub fn step_of(n: &Note, k: usize, tempo_bpm: f32) -> Step {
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

/// A melody track's steps, read out of its notes: `STEPS` of them from step
/// `first`, a step no note is in reach of left blank.
pub fn steps_view(notes: &[Note], first: u32, tempo_bpm: f32) -> Vec<Step> {
    chosen(notes, first, is_melody)
        .iter()
        .enumerate()
        .map(|(k, c)| {
            c.map_or_else(Step::default, |i| {
                step_of(&notes[i], first as usize + k, tempo_bpm)
            })
        })
        .collect()
}

/// A drums lane's hits, read out of the notes that name its place: a
/// velocity for each of the `STEPS` steps from `first`, 0 where it doesn't
/// hit.
pub fn hits_view(notes: &[Note], first: u32, lane: usize) -> Vec<u8> {
    chosen(notes, first, |n| n.lane == Some(lane))
        .iter()
        .map(|c| c.map_or(0, |i| notes[i].velocity))
        .collect()
}

/// The order notes are kept in: by start, then pitch, lane, velocity, length
/// and whether they sound. Ties past that are two notes alike in every field
/// but their id, so any order of them reads the same.
pub fn order_key(n: &Note) -> (u32, i8, Option<usize>, u8, u32, bool) {
    (n.start, n.pitch, n.lane, n.velocity, n.length, n.on)
}

pub fn sort(notes: &mut [Note]) {
    notes.sort_by_key(order_key);
}

/// Makes the melody notes show `steps` from step `first`; a note outside
/// those `STEPS` steps is never touched. Only a step whose view differs from
/// what is wanted is touched, and only the fields that differ: a hold or a
/// nudge that wasn't edited keeps its exact ticks. The view is compared at
/// `shown_at`, the tempo the steps were read at; a nudge being written is
/// typed at `written_at`.
pub fn apply_steps(
    notes: &mut Vec<Note>,
    first: u32,
    steps: &[Step],
    shown_at: f32,
    written_at: f32,
) {
    let pick = chosen(notes, first, is_melody);
    let blank = Step::default();
    let mut dead = vec![false; notes.len()];
    let mut added = Vec::new();
    for (k, pick) in pick.iter().enumerate() {
        let want = steps.get(k).copied().unwrap_or(blank);
        let step = first as usize + k;
        let at = (step as u32 * TICKS_PER_STEP) as i64;
        match *pick {
            Some(i) => {
                let have = step_of(&notes[i], step, shown_at);
                if have == want {
                    continue;
                }
                if want == blank {
                    dead[i] = true;
                    continue;
                }
                let n = &mut notes[i];
                n.on = want.on;
                n.pitch = want.pitch;
                n.velocity = want.velocity;
                if want.hold != have.hold {
                    n.length = u32::from(want.hold) * TICKS_PER_STEP;
                }
                if want.nudge != have.nudge {
                    n.start = (at + i64::from(nudge_ticks(want.nudge, written_at))).max(0) as u32;
                }
            }
            None if want == blank => {}
            None => added.push(Note {
                on: want.on,
                start: (at + i64::from(nudge_ticks(want.nudge, written_at))).max(0) as u32,
                length: u32::from(want.hold) * TICKS_PER_STEP,
                pitch: want.pitch,
                velocity: want.velocity,
                ..Note::default()
            }),
        }
    }
    let mut keep = dead.iter().map(|d| !d);
    notes.retain(|_| keep.next().unwrap_or(true));
    notes.extend(added);
    sort(notes);
}

/// Makes the hits on `lane` show `hits`, as `apply_steps` does.
pub fn apply_hits(notes: &mut Vec<Note>, first: u32, lane: usize, hits: &[u8]) {
    let pick = chosen(notes, first, |n| n.lane == Some(lane));
    let mut dead = vec![false; notes.len()];
    let mut added = Vec::new();
    for (k, pick) in pick.iter().enumerate() {
        let want = hits.get(k).copied().unwrap_or(0).min(HIT_MAX);
        let have = pick.map_or(0, |i| notes[i].velocity);
        if have == want {
            continue;
        }
        match (*pick, want) {
            (Some(i), 0) => dead[i] = true,
            (Some(i), v) => notes[i].velocity = v,
            (None, v) => added.push(Note {
                start: (first + k as u32) * TICKS_PER_STEP,
                velocity: v,
                lane: Some(lane),
                ..Note::default()
            }),
        }
    }
    let mut keep = dead.iter().map(|d| !d);
    notes.retain(|_| keep.next().unwrap_or(true));
    notes.extend(added);
    sort(notes);
}

/// Gives each of `new` the tree node of a note in `old` that is the same
/// note (every field alike), each old note once, so a write that sends back
/// what a track already holds touches nothing in the tree.
pub fn keep_nodes(old: &[Note], new: &mut [Note]) {
    let mut taken = vec![false; old.len()];
    for n in new.iter_mut().filter(|n| n.node.is_none()) {
        if let Some(i) = old
            .iter()
            .enumerate()
            .position(|(i, o)| !taken[i] && o.node.is_some() && o == n)
        {
            taken[i] = true;
            n.node = old[i].node;
        }
    }
}

/// Whether `notes` are exactly what `steps` (and nothing else) would make:
/// a track like that is told whole by its steps, and any other needs its
/// notes listed.
pub fn steps_tell_all(notes: &[Note], steps: &[Step], tempo_bpm: f32) -> bool {
    let mut made = Vec::new();
    apply_steps(&mut made, 0, steps, tempo_bpm, tempo_bpm);
    let mut have: Vec<Note> = notes.iter().filter(|n| is_melody(n)).copied().collect();
    sort(&mut have);
    made == have
}

/// The same for a drums track's lanes' `hits`.
pub fn hits_tell_all(notes: &[Note], lanes: &[&[u8]]) -> bool {
    let mut made = Vec::new();
    for (place, hits) in lanes.iter().enumerate() {
        apply_hits(&mut made, 0, place, hits);
    }
    let mut have: Vec<Note> = notes.iter().filter(|n| n.lane.is_some()).copied().collect();
    sort(&mut have);
    made == have
}

/// Brings every note into range: the pitch to two octaves, the velocity to
/// the most a step or a hit takes.
pub fn sanitise(notes: &mut [Note]) {
    for n in notes {
        n.pitch = n.pitch.clamp(-PITCH_RANGE, PITCH_RANGE);
        n.velocity = n.velocity.min(if n.lane.is_some() {
            HIT_MAX
        } else {
            VELOCITY_MAX
        });
    }
}

/// The notes as the engine's events. A melody track's are its melody notes
/// that are on; a drums track's are the hits whose lane has a kit slot
/// (`slots`, by the lane's place), sounding. Whatever the engine can't play
/// is left out here and stays in the notes.
pub fn events<'a>(
    notes: &'a [Note],
    drums: bool,
    slots: &'a [usize],
) -> impl Iterator<Item = Event> + 'a {
    notes.iter().filter(|n| n.on).filter_map(move |n| {
        let lane = match (drums, n.lane) {
            (false, None) => 0,
            (true, Some(l)) => *slots.get(l)? as u8,
            _ => return None,
        };
        if drums && n.velocity == 0 {
            return None;
        }
        Some(Event {
            tick: n.start,
            length: n.length,
            pitch: if drums { 0 } else { n.pitch },
            velocity: n.velocity,
            lane,
            swung: false,
        })
    })
}

/// A schedule of `notes`, `length` sixteenths long.
pub fn schedule(notes: &[Note], drums: bool, slots: &[usize], length: u32) -> Schedule {
    Schedule::from_notes(length * TICKS_PER_STEP, events(notes, drums, slots))
}

// One-note edits, as the roll makes them (epic 64, story k).

/// One edit to one note of a melody pattern. Times are in ticks from the
/// pattern's start. A note is named by its runtime id from the webview and by
/// its node here. Unless `free` (Cmd held), a time the edit changes lands on a
/// sixteenth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum NoteEdit<Id = u64> {
    Add {
        start: u32,
        length: u32,
        pitch: i8,
        #[serde(default)]
        free: bool,
    },
    Move {
        note: Id,
        start: u32,
        pitch: i8,
        #[serde(default)]
        free: bool,
    },
    Resize {
        note: Id,
        length: u32,
        #[serde(default)]
        free: bool,
    },
    Delete {
        note: Id,
    },
}

/// The shortest a note can be drawn or stretched to with Cmd held.
pub const FREE_MIN: u32 = TICKS_PER_STEP / 8;

impl<Id: Copy> NoteEdit<Id> {
    /// The name of the undo step.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Add { .. } => "Add Note",
            Self::Move { .. } => "Move Note",
            Self::Resize { .. } => "Resize Note",
            Self::Delete { .. } => "Delete Note",
        }
    }

    /// The same edit naming its note another way.
    pub fn try_map<T>(
        &self,
        f: impl FnOnce(Id) -> Result<T, String>,
    ) -> Result<NoteEdit<T>, String> {
        Ok(match *self {
            Self::Add {
                start,
                length,
                pitch,
                free,
            } => NoteEdit::Add {
                start,
                length,
                pitch,
                free,
            },
            Self::Move {
                note,
                start,
                pitch,
                free,
            } => NoteEdit::Move {
                note: f(note)?,
                start,
                pitch,
                free,
            },
            Self::Resize { note, length, free } => NoteEdit::Resize {
                note: f(note)?,
                length,
                free,
            },
            Self::Delete { note } => NoteEdit::Delete { note: f(note)? },
        })
    }
}

/// The nearest sixteenth.
fn snapped(tick: u32) -> u32 {
    tick.saturating_add(TICKS_PER_STEP / 2) / TICKS_PER_STEP * TICKS_PER_STEP
}

fn clamp_pitch(pitch: i8) -> i8 {
    pitch.clamp(-PITCH_RANGE, PITCH_RANGE)
}

/// Where a note put at `start` goes in a pattern `length` ticks long: inside
/// it, and on a sixteenth unless `free`.
fn placed(start: u32, length: u32, free: bool) -> u32 {
    let last = length.saturating_sub(1);
    if free {
        start.min(last)
    } else {
        snapped(start).min(last / TICKS_PER_STEP * TICKS_PER_STEP)
    }
}

/// A held length for a note at `start`: its end on a sixteenth past the start,
/// or with `free` wherever it was put.
fn stretched(start: u32, held: u32, free: bool) -> u32 {
    let held = held.min(LENGTH_MAX * TICKS_PER_STEP);
    if free {
        held.max(FREE_MIN)
    } else {
        let next = start / TICKS_PER_STEP * TICKS_PER_STEP + TICKS_PER_STEP;
        snapped(start.saturating_add(held)).max(next) - start
    }
}

/// The ticks a note takes: one with no length of its own, the patch's Hold,
/// counts as its step.
fn span(n: &Note) -> (u32, u32) {
    let held = if n.length == 0 {
        TICKS_PER_STEP
    } else {
        n.length
    };
    (n.start, n.start.saturating_add(held))
}

fn overlap(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// Makes room for note `at`, which took the ticks `before` (none, it is new).
/// A track plays one note at a time, so a note it now runs over, and didn't
/// before, is cut short: one starting earlier ends where it begins, one
/// starting under it begins where it ends, and one covered entirely is
/// removed. A switched-off note in the step it now starts on goes too, or the
/// steps would show that in its place. Answers where note `at` now is.
fn make_room(notes: &mut Vec<Note>, at: usize, before: Option<(u32, u32)>, length: u32) -> usize {
    let mine = span(&notes[at]);
    let step = step_in_reach(mine.0);
    let mut kept = Vec::with_capacity(notes.len());
    let mut now = 0;
    for (i, mut n) in std::mem::take(notes).into_iter().enumerate() {
        if i == at {
            now = kept.len();
        } else if !is_melody(&n) {
        } else if !n.on {
            if step.is_some() && step_in_reach(n.start) == step {
                continue;
            }
        } else {
            let theirs = span(&n);
            if overlap(theirs, mine) && !before.is_some_and(|b| overlap(theirs, b)) {
                if theirs.0 < mine.0 {
                    n.length = mine.0 - theirs.0;
                } else if theirs.1 > mine.1 && mine.1 < length {
                    if n.length > 0 {
                        n.length = theirs.1 - mine.1;
                    }
                    n.start = mine.1;
                } else {
                    continue;
                }
            }
        }
        kept.push(n);
    }
    *notes = kept;
    now
}

/// Makes `edit` to the notes of a melody pattern `length` ticks long, `is`
/// telling which note an edit names. Every value the edit doesn't change stays
/// as it was. Answers the place of the note added, moved or stretched, none
/// for a delete; a note that isn't there is refused.
pub fn edit_note<Id: Copy>(
    notes: &mut Vec<Note>,
    length: u32,
    edit: &NoteEdit<Id>,
    is: impl Fn(&Note, Id) -> bool,
) -> Result<Option<usize>, String> {
    let find = |notes: &[Note], id: Id| {
        notes
            .iter()
            .position(|n| is_melody(n) && is(n, id))
            .ok_or_else(|| "that note is no longer in the pattern".to_string())
    };
    Ok(match *edit {
        NoteEdit::Add {
            start,
            length: held,
            pitch,
            free,
        } => {
            let start = placed(start, length, free);
            notes.push(Note {
                start,
                length: stretched(start, held, free),
                pitch: clamp_pitch(pitch),
                ..Note::default()
            });
            let at = notes.len() - 1;
            Some(make_room(notes, at, None, length))
        }
        NoteEdit::Move {
            note,
            start,
            pitch,
            free,
        } => {
            let at = find(notes, note)?;
            let before = span(&notes[at]);
            // A move that changes only the pitch leaves an off-grid start be.
            if start != notes[at].start {
                notes[at].start = placed(start, length, free);
            }
            notes[at].pitch = clamp_pitch(pitch);
            // Only a change in time runs over anything.
            Some(if span(&notes[at]) == before {
                at
            } else {
                make_room(notes, at, Some(before), length)
            })
        }
        NoteEdit::Resize {
            note,
            length: held,
            free,
        } => {
            let at = find(notes, note)?;
            let before = span(&notes[at]);
            if held == notes[at].length {
                Some(at)
            } else {
                notes[at].length = stretched(notes[at].start, held, free);
                Some(make_room(notes, at, Some(before), length))
            }
        }
        NoteEdit::Delete { note } => {
            let at = find(notes, note)?;
            notes.remove(at);
            None
        }
    })
}

// Whole-pattern edits, on notes. Each acts on a melody track's notes.

/// The bar a note counts as being in: its step's, else the one it starts in.
fn bar_of(n: &Note) -> usize {
    owner(n.start) / BAR
}

/// Removes the notes starting in bar `bar`, off-grid ones too.
pub fn clear_bar(notes: &mut Vec<Note>, bar: usize) {
    notes.retain(|n| !is_melody(n) || bar_of(n) != bar);
}

/// Copies the notes of bar `from` into bar `to`, replacing what was there:
/// each at the same place in its bar, and keeping its length.
pub fn copy_bar(notes: &mut Vec<Note>, from: usize, to: usize) {
    let moved: Vec<Note> = notes
        .iter()
        .filter(|n| is_melody(n) && bar_of(n) == from)
        .map(|n| {
            shifted(
                n,
                (to as i64 - from as i64) * (BAR as u32 * TICKS_PER_STEP) as i64,
            )
        })
        .collect();
    notes.retain(|n| !is_melody(n) || bar_of(n) != to);
    notes.extend(moved);
    sort(notes);
}

/// A copy of `n` moved `by` ticks, held at the pattern's start, with no node
/// of its own yet.
fn shifted(n: &Note, by: i64) -> Note {
    Note {
        node: None,
        start: (i64::from(n.start) + by).max(0) as u32,
        ..*n
    }
}

/// `owner` within a pattern of `steps` steps: a note just short of its end,
/// in reach of the step past it, is on its last step.
fn owner_within(start: u32, steps: usize) -> usize {
    let k = owner(start);
    if k == steps && start < steps as u32 * TICKS_PER_STEP {
        k - 1
    } else {
        k
    }
}

/// Plays the first `steps` steps twice: the notes of steps `steps..2 × steps`
/// become copies of those of `0..steps`.
pub fn duplicate(notes: &mut Vec<Note>, steps: usize) {
    let by = (steps as u32 * TICKS_PER_STEP) as i64;
    let copies: Vec<Note> = notes
        .iter()
        .filter(|n| is_melody(n) && owner_within(n.start, steps) < steps)
        .map(|n| shifted(n, by))
        .collect();
    notes.retain(|n| !is_melody(n) || !(steps..steps * 2).contains(&owner_within(n.start, steps)));
    notes.extend(copies);
    sort(notes);
}

/// Slides the notes of the first `steps` steps `by` whole steps later,
/// wrapping round the pattern.
pub fn rotate(notes: &mut [Note], steps: usize, by: usize) {
    let span = (steps as u32 * TICKS_PER_STEP) as u64;
    for n in notes
        .iter_mut()
        .filter(|n| is_melody(n) && owner_within(n.start, steps) < steps)
    {
        n.start = ((u64::from(n.start) + (by as u32 * TICKS_PER_STEP) as u64) % span) as u32;
    }
    sort(notes);
}

/// Moves the pitch of every melody note, or those of one bar, by `semis`.
pub fn transpose(notes: &mut [Note], semis: i32, bar: Option<usize>) {
    for n in notes
        .iter_mut()
        .filter(|n| is_melody(n) && bar.is_none_or(|b| bar_of(n) == b))
    {
        n.pitch = (i32::from(n.pitch) + semis)
            .clamp(-i32::from(PITCH_RANGE), i32::from(PITCH_RANGE)) as i8;
    }
}

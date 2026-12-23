//! The roll's one-note edits (epic 64, story k): each one step of Undo, every
//! other note left as it was.

use std::path::Path;

use crate::clips::{RollNote, RollNotes};
use crate::notes::{edit_note, NoteEdit};
use crate::object_model::{self as om, ShardEdit};
use crate::session_tests::{melody_rig, rig, Rig};
use crate::tracker::Note;

fn tree(r: &Rig) -> String {
    r.session.read(|d| d.tree().serialise())
}

fn steps(r: &Rig) -> usize {
    r.session.history_labels().0.len()
}

/// The id of track `track`'s first pattern.
fn pattern(r: &Rig, track: usize) -> u64 {
    r.session.timeline().tracks[track].patterns[0].id
}

fn roll(r: &Rig) -> RollNotes {
    r.session.roll_notes(pattern(r, 0)).unwrap()
}

/// Every value of every note of track 0's shown pattern, by node.
fn held(r: &Rig) -> Vec<Note> {
    r.session.plan().tracker.tracks[0].notes.clone()
}

fn at(r: &Rig, start: u32) -> RollNote {
    *roll(r).notes.iter().find(|n| n.start == start).unwrap()
}

fn edit(r: &Rig, e: NoteEdit) -> Option<u64> {
    r.session.edit_notes(pattern(r, 0), &e).unwrap()
}

/// `melody_rig`'s four notes, one with a velocity and one nudged off the grid.
fn four() -> Rig {
    let r = melody_rig();
    let mut t = r.session.tracker();
    t.tracks[0].steps[4].velocity = 90;
    t.tracks[0].steps[8].nudge = 20;
    r.session.set_tracker(t).unwrap();
    r
}

/// An edit made from the roll as it stands.
type Op = Box<dyn Fn(&Rig) -> NoteEdit>;

#[test]
fn each_op_is_one_undo_step_and_leaves_every_other_note_as_it_was() {
    let r = four();
    let nudged = held(&r)[2].start;
    assert_ne!(nudged % 240, 0, "the third note is off the grid");
    let ops: [(&str, Op); 4] = [
        (
            "Add Note",
            Box::new(|_| NoteEdit::Add {
                start: 2 * 240,
                length: 240,
                pitch: 7,
                free: false,
            }),
        ),
        (
            "Move Note",
            Box::new(|r| NoteEdit::Move {
                note: at(r, 960).id,
                start: 6 * 240,
                pitch: -3,
                free: false,
            }),
        ),
        (
            "Resize Note",
            Box::new(|r| NoteEdit::Resize {
                note: at(r, 960).id,
                length: 700,
                free: false,
            }),
        ),
        (
            "Delete Note",
            Box::new(|r| NoteEdit::Delete {
                note: at(r, 960).id,
            }),
        ),
    ];
    for (label, make) in ops {
        let e = make(&r);
        let (before, was, count) = (tree(&r), held(&r), steps(&r));
        let id = edit(&r, e);
        assert_eq!(steps(&r), count + 1, "{label}");
        let now = held(&r);
        // The note the edit names: the one at step 4, or the one added.
        let edited = |n: &Note| (n.start == 960 && label != "Add Note") || n.pitch == 7;
        for n in was.iter().filter(|n| !edited(n)) {
            assert!(
                now.iter().any(|m| m.node == n.node && m == n),
                "{label} left {n:?}"
            );
        }
        assert_eq!(id.is_none(), label == "Delete Note", "{label}");
        assert_eq!(r.session.undo().unwrap().as_deref(), Some(label));
        assert_eq!(tree(&r), before, "undoing {label}");
    }
    // What a move and a stretch don't name stays.
    edit(
        &r,
        NoteEdit::Move {
            note: at(&r, 960).id,
            start: 1440,
            pitch: -3,
            free: false,
        },
    );
    let moved = held(&r).into_iter().find(|n| n.start == 1440).unwrap();
    assert_eq!((moved.velocity, moved.pitch), (90, -3));
    // By pitch alone, an off-grid note stays off the grid.
    edit(
        &r,
        NoteEdit::Move {
            note: at(&r, nudged).id,
            start: nudged,
            pitch: 5,
            free: false,
        },
    );
    assert_eq!(at(&r, nudged).pitch, 5);
    // An edit that changes nothing is no step.
    let count = steps(&r);
    edit(
        &r,
        NoteEdit::Move {
            note: at(&r, nudged).id,
            start: nudged,
            pitch: 5,
            free: false,
        },
    );
    assert_eq!(steps(&r), count);
}

#[test]
fn times_snap_to_sixteenths_unless_free() {
    let r = melody_rig();
    let add = |start, free| NoteEdit::Add {
        start,
        length: 300,
        pitch: 2,
        free,
    };
    edit(&r, add(530, false));
    assert_eq!((at(&r, 480).start, at(&r, 480).length), (480, 240));
    edit(&r, add(1500, true));
    assert_eq!(at(&r, 1500).length, 300);
}

#[test]
fn the_steps_show_what_the_roll_made() {
    let r = melody_rig();
    let id = edit(
        &r,
        NoteEdit::Add {
            start: 480,
            length: 480,
            pitch: 5,
            free: false,
        },
    )
    .unwrap();
    let step = |k: usize| r.session.tracker().tracks[0].steps[k];
    assert!(step(2).on);
    assert_eq!((step(2).pitch, step(2).hold), (5, 2));
    edit(
        &r,
        NoteEdit::Move {
            note: id,
            start: 1440,
            pitch: 9,
            free: false,
        },
    );
    assert!(!step(2).on);
    assert_eq!((step(6).pitch, step(6).hold), (9, 2));
    // The clips draw it too.
    let drawn = r.session.pattern_notes(pattern(&r, 0)).unwrap();
    assert!(drawn.notes.contains(&(1440, 480, 9, 0)));
}

#[test]
fn a_note_or_pattern_that_has_gone_is_refused() {
    let r = melody_rig();
    let note = at(&r, 0).id;
    let id = pattern(&r, 0);
    edit(&r, NoteEdit::Delete { note });
    let count = steps(&r);
    let again = NoteEdit::Delete { note };
    assert!(r.session.edit_notes(id, &again).is_err());
    assert!(r.session.edit_notes(999_999, &again).is_err());
    assert!(r.session.roll_notes(999_999).is_err());
    assert_eq!(steps(&r), count);
    // A kit's pattern has no roll.
    let drums = rig();
    let kit = pattern(&drums, 1);
    assert!(drums.session.roll_notes(kit).is_err());
    let add = NoteEdit::Add {
        start: 0,
        length: 240,
        pitch: 0,
        free: false,
    };
    assert!(drums.session.edit_notes(kit, &add).is_err());
    assert_eq!(steps(&drums), 0);
}

/// Notes as `(start, length)`, the pure edit applied to the one starting at
/// the edit's `note`.
fn cut(notes: &[(u32, u32)], e: NoteEdit<u32>) -> Vec<(u32, u32)> {
    let mut all: Vec<Note> = notes
        .iter()
        .map(|&(start, length)| Note {
            start,
            length,
            ..Note::default()
        })
        .collect();
    edit_note(&mut all, 3840, &e, |n, start| n.start == start).unwrap();
    let mut out: Vec<(u32, u32)> = all.iter().map(|n| (n.start, n.length)).collect();
    out.sort_unstable();
    out
}

#[test]
fn a_note_over_another_cuts_it_short() {
    let to = |note, start| NoteEdit::Move {
        note,
        start,
        pitch: 0,
        free: false,
    };
    // Over its tail: it ends where the moved note starts.
    assert_eq!(
        cut(&[(0, 960), (1920, 240)], to(1920, 480)),
        [(0, 480), (480, 240)]
    );
    // Over its head: it starts where the moved note ends.
    assert_eq!(
        cut(&[(960, 960), (2880, 480)], to(2880, 720)),
        [(720, 480), (1200, 720)]
    );
    // Over all of it: removed.
    assert_eq!(cut(&[(480, 240), (1920, 960)], to(1920, 240)), [(240, 960)]);
    // Stretched into the next note, and over one with the patch's Hold.
    let stretch = NoteEdit::Resize {
        note: 0,
        length: 1200,
        free: false,
    };
    assert_eq!(
        cut(&[(0, 240), (480, 0), (960, 480)], stretch),
        [(0, 1200), (1200, 240)]
    );
    // Notes that already ran over each other are left alone.
    let shorter = NoteEdit::Resize {
        note: 0,
        length: 4800,
        free: false,
    };
    assert_eq!(
        cut(&[(0, 5280), (100, 0), (610, 0)], shorter),
        [(0, 4800), (100, 0), (610, 0)]
    );
}

#[test]
fn two_thousand_notes_in_48_bars() {
    let r = melody_rig();
    let mut t = r.session.tracker();
    t.tracks[0].length = 48 * 16;
    r.session.set_tracker(t).unwrap();
    let node = r.session.plan().tracker.tracks[0].shown.unwrap();
    let many: Vec<Note> = (0..2000)
        .map(|i| Note {
            start: i * 92,
            length: 80,
            pitch: (i % 13) as i8 - 6,
            ..Note::default()
        })
        .collect();
    r.session
        .edit("Fill", None, |tx| {
            let was = om::notes::read_notes(tx.at(node).unwrap(), &[]);
            tx.change_notes(node, &was, &many)
        })
        .unwrap();
    assert_eq!(roll(&r).length, 48 * 3840);
    assert_eq!(roll(&r).notes.len(), 2000);
    let was = held(&r);
    let note = at(&r, 1000 * 92).id;
    let count = steps(&r);
    edit(
        &r,
        NoteEdit::Move {
            note,
            start: 1000 * 92,
            pitch: 20,
            free: false,
        },
    );
    assert_eq!(steps(&r), count + 1);
    let now = held(&r);
    assert_eq!(now.len(), 2000);
    assert_eq!(was.iter().filter(|n| !now.contains(n)).count(), 1);
}

#[test]
fn long_and_off_grid_shows_its_bass_note_whole() {
    let r = rig();
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sketches/notes/long-and-off-grid.shard");
    r.session.open(&file).unwrap();
    let notes = roll(&r).notes;
    let bass = notes.iter().find(|n| n.start == 0).unwrap();
    assert_eq!((bass.length, bass.pitch), (22 * 240, -12));
    assert!(notes.iter().any(|n| n.start == 100));
}

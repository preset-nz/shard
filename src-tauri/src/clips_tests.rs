//! Every clip edit, on every kind of overlap (epic 64, story 4). The session's
//! side of them (one undo step, the shown pattern) is in `session_tests.rs`.

use super::*;
use crate::session_tests::{melody_rig, rig, Rig};

const B: u32 = BAR_TICKS;

/// A clip as (start, length, offset) in bars and its pattern's label.
type Held = (u32, u32, u32, String);

fn held(r: &Rig, track: usize) -> Vec<Held> {
    let t = r.session.timeline().tracks.swap_remove(track);
    t.clips
        .iter()
        .map(|c| {
            let label = t
                .patterns
                .iter()
                .find(|p| Some(p.id) == c.pattern)
                .map_or_else(String::new, |p| p.label.clone());
            (c.start / B, c.length / B, c.offset / B, label)
        })
        .collect()
}

fn labels(r: &Rig, track: usize) -> Vec<String> {
    let t = r.session.timeline().tracks.swap_remove(track);
    let mut labels: Vec<String> = t.patterns.into_iter().map(|p| p.label).collect();
    labels.sort();
    labels
}

fn h(start: u32, length: u32, offset: u32, label: &str) -> Held {
    (start, length, offset, label.into())
}

/// The id of the clip of `track` starting at bar `at`.
fn clip(r: &Rig, track: usize, at: u32) -> u64 {
    r.session.timeline().tracks[track]
        .clips
        .iter()
        .find(|c| c.start == at * B)
        .expect("a clip there")
        .id
}

fn pattern(r: &Rig, track: usize, label: &str) -> u64 {
    r.session.timeline().tracks[track]
        .patterns
        .iter()
        .find(|p| p.label == label)
        .expect("that pattern")
        .id
}

fn edit(r: &Rig, e: ClipEdit) {
    r.session.edit_clips(&e).unwrap();
}

fn add(r: &Rig, track: usize, at: u32, bars: u32) {
    edit(
        r,
        ClipEdit::Add {
            track,
            start: at * B,
            length: bars * B,
        },
    );
}

/// One melody track with a single clip over bars 2 to 6, playing a four-bar
/// pattern, "B".
fn one_clip() -> Rig {
    let r = melody_rig();
    add(&r, 0, 2, 4);
    edit(
        &r,
        ClipEdit::Delete {
            clip: clip(&r, 0, 0),
        },
    );
    assert_eq!(held(&r, 0), [h(2, 4, 0, "B")]);
    r
}

#[test]
fn a_cut_is_named_for_every_way_two_spans_meet() {
    let held = (4, 8);
    assert_eq!(cut(held, (0, 4)), Cut::Apart);
    assert_eq!(cut(held, (8, 9)), Cut::Apart);
    assert_eq!(cut(held, (4, 8)), Cut::Covered);
    assert_eq!(cut(held, (0, 9)), Cut::Covered);
    assert_eq!(cut(held, (2, 5)), Cut::StartsAt(5));
    assert_eq!(cut(held, (4, 5)), Cut::StartsAt(5));
    assert_eq!(cut(held, (6, 12)), Cut::EndsAt(6));
    assert_eq!(cut(held, (6, 8)), Cut::EndsAt(6));
    assert_eq!(cut(held, (5, 7)), Cut::Split(5, 7));
}

#[test]
fn patterns_are_lettered_past_z() {
    let got: Vec<String> = [0, 1, 25, 26, 27, 51, 52, 701, 702]
        .into_iter()
        .map(letters)
        .collect();
    assert_eq!(got, ["A", "B", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"]);
}

/// The edits that put a two-bar clip down at bar `at`, over `one_clip`: a new
/// one, and one from bar 12 moved, resized and duplicated there.
fn put_down(how: &str, at: u32, bars: u32) -> Rig {
    let r = one_clip();
    match how {
        "add" => add(&r, 0, at, bars),
        _ => {
            add(&r, 0, 12, bars);
            let from = clip(&r, 0, 12);
            match how {
                "move" => edit(
                    &r,
                    ClipEdit::Move {
                        clip: from,
                        track: 0,
                        start: at * B,
                    },
                ),
                "resize" => edit(
                    &r,
                    ClipEdit::Resize {
                        clip: from,
                        start: at * B,
                        length: bars * B,
                    },
                ),
                "duplicate" => edit(
                    &r,
                    ClipEdit::Duplicate {
                        clip: from,
                        track: None,
                        start: Some(at * B),
                    },
                ),
                other => panic!("{other}"),
            }
        }
    }
    r
}

#[test]
fn a_clip_put_down_replaces_what_it_covers() {
    for how in ["add", "move", "resize", "duplicate"] {
        // What is left of the clip over bars 2 to 6, "B".
        let left =
            |r: &Rig| -> Vec<Held> { held(r, 0).into_iter().filter(|c| c.3 == "B").collect() };
        let covered = put_down(how, 1, 6);
        assert_eq!(left(&covered), [], "{how}");
        assert!(!labels(&covered, 0).contains(&"B".into()), "{how}");
        assert_eq!(left(&put_down(how, 2, 4)), [], "{how} exactly over");
        let start = put_down(how, 1, 2);
        assert_eq!(left(&start), [h(3, 3, 1, "B")], "{how} over its start");
        let end = put_down(how, 5, 2);
        assert_eq!(left(&end), [h(2, 3, 0, "B")], "{how} over its end");
        let middle = put_down(how, 3, 1);
        assert_eq!(
            left(&middle),
            [h(2, 1, 0, "B"), h(4, 2, 2, "B")],
            "{how} in its middle"
        );
        for r in [covered, start, end, middle] {
            let mut to = 0;
            for c in held(&r, 0) {
                assert!(c.0 >= to, "{how}: {:?} overlaps", held(&r, 0));
                to = c.0 + c.1;
            }
        }
    }
}

#[test]
fn an_added_clip_has_a_new_empty_pattern_of_its_length_and_is_selected() {
    let r = melody_rig();
    add(&r, 0, 4, 8);
    assert_eq!(held(&r, 0), [h(0, 1, 0, "A"), h(4, 8, 0, "B")]);
    let b = pattern(&r, 0, "B");
    let t = r.session.timeline();
    let b = t.tracks[0].patterns.iter().find(|p| p.id == b).unwrap();
    assert_eq!(b.length, 8 * B);
    assert_eq!(t.selected, Some(clip(&r, 0, 4)));
    assert_eq!(t.loop_end, B, "a new clip leaves the loop alone");
}

#[test]
fn a_resized_left_edge_keeps_the_notes_where_they_were() {
    let r = one_clip();
    let c = clip(&r, 0, 2);
    let resize = |clip, start: u32, length: u32| {
        edit(
            &r,
            ClipEdit::Resize {
                clip,
                start: start * B,
                length: length * B,
            },
        )
    };
    resize(c, 3, 3);
    assert_eq!(held(&r, 0), [h(3, 3, 1, "B")]);
    // Dragged out past where it began, the pattern goes round backwards.
    resize(c, 0, 6);
    assert_eq!(held(&r, 0), [h(0, 6, 2, "B")]);
    resize(c, 0, 9);
    assert_eq!(held(&r, 0), [h(0, 9, 2, "B")]);
}

#[test]
fn a_clip_moved_to_another_melody_track_takes_a_copy_of_its_pattern() {
    let r = melody_rig();
    r.session.add_track(false).unwrap();
    let mut t = r.session.tracker();
    t.tracks[0].steps[3].on = true;
    r.session.set_tracker(t).unwrap();
    let c = clip(&r, 0, 0);
    r.session.select_clip(Some(c)).unwrap();
    edit(
        &r,
        ClipEdit::Move {
            clip: c,
            track: 1,
            start: 2 * B,
        },
    );
    assert_eq!(held(&r, 0), []);
    assert_eq!(labels(&r, 0), Vec::<String>::new(), "its last clip left");
    assert_eq!(held(&r, 1), [h(0, 1, 0, "A"), h(2, 1, 0, "B")]);
    let selected = r.session.timeline().selected;
    assert_eq!(selected, Some(clip(&r, 1, 2)));
    assert_eq!(r.session.selected_track(), Some(1));
    assert!(r.session.tracker().tracks[1].steps[3].on, "its notes came");
}

#[test]
fn a_clip_never_goes_between_melody_and_drums() {
    let r = rig();
    let before = r.session.read(|d| d.tree().serialise());
    let (melody, drums) = (clip(&r, 0, 0), clip(&r, 1, 0));
    for e in [
        ClipEdit::Move {
            clip: melody,
            track: 1,
            start: 0,
        },
        ClipEdit::Move {
            clip: drums,
            track: 0,
            start: 0,
        },
        ClipEdit::Duplicate {
            clip: melody,
            track: Some(1),
            start: None,
        },
    ] {
        assert!(r.session.edit_clips(&e).is_err(), "{e:?}");
    }
    assert_eq!(r.session.read(|d| d.tree().serialise()), before);
}

#[test]
fn a_duplicate_lands_right_after_and_is_linked() {
    let r = one_clip();
    edit(
        &r,
        ClipEdit::Duplicate {
            clip: clip(&r, 0, 2),
            track: None,
            start: None,
        },
    );
    assert_eq!(held(&r, 0), [h(2, 4, 0, "B"), h(6, 4, 0, "B")]);
    assert_eq!(labels(&r, 0), ["B"]);
    assert_eq!(r.session.timeline().selected, Some(clip(&r, 0, 6)));
}

#[test]
fn make_unique_copies_a_linked_pattern_and_leaves_a_lone_one() {
    let r = one_clip();
    let c = clip(&r, 0, 2);
    let before = r.session.history().0;
    edit(&r, ClipEdit::MakeUnique { clip: c });
    assert_eq!(r.session.history().0, before, "nothing to unlink");
    edit(
        &r,
        ClipEdit::Duplicate {
            clip: c,
            track: None,
            start: None,
        },
    );
    edit(&r, ClipEdit::MakeUnique { clip: c });
    assert_eq!(held(&r, 0), [h(2, 4, 0, "A"), h(6, 4, 0, "B")]);
    let t = r.session.timeline();
    assert_eq!(
        t.tracks[0].patterns[0].length,
        t.tracks[0].patterns[1].length
    );
}

#[test]
fn a_drums_pattern_made_unique_keeps_its_hits_on_their_lanes() {
    let r = rig();
    let mut t = r.session.tracker();
    t.tracks[1].drums.as_mut().unwrap().lanes[1].hits[4] = 100;
    r.session.set_tracker(t).unwrap();
    let events = r.session.tracker().tracks[1].event_count();
    edit(
        &r,
        ClipEdit::Duplicate {
            clip: clip(&r, 1, 0),
            track: None,
            start: None,
        },
    );
    let second = clip(&r, 1, 1);
    edit(&r, ClipEdit::MakeUnique { clip: second });
    assert_eq!(labels(&r, 1), ["A", "B"]);
    r.session.select_clip(Some(second)).unwrap();
    let kit = r.session.tracker().tracks[1].drums.clone().unwrap();
    assert_eq!(kit.lanes[1].hits[4], 100);
    assert_eq!(r.session.tracker().tracks[1].event_count(), 2 * events);
    assert_eq!(kit.lanes.len(), 4, "the copy is no lane");
}

#[test]
fn a_pattern_goes_with_its_last_clip_and_not_before() {
    let r = one_clip();
    add(&r, 0, 12, 1);
    edit(
        &r,
        ClipEdit::Duplicate {
            clip: clip(&r, 0, 2),
            track: None,
            start: None,
        },
    );
    edit(
        &r,
        ClipEdit::Delete {
            clip: clip(&r, 0, 2),
        },
    );
    assert_eq!(labels(&r, 0), ["A", "B"]);
    edit(
        &r,
        ClipEdit::Delete {
            clip: clip(&r, 0, 6),
        },
    );
    assert_eq!(labels(&r, 0), ["A"]);
    edit(
        &r,
        ClipEdit::Delete {
            clip: clip(&r, 0, 12),
        },
    );
    assert_eq!(labels(&r, 0), Vec::<String>::new());
    assert_eq!(r.session.tracker().tracks[0].pattern, None);
}

#[test]
fn a_clip_changes_to_another_pattern_or_a_new_one() {
    let r = one_clip();
    add(&r, 0, 8, 1);
    let second = clip(&r, 0, 8);
    let b = pattern(&r, 0, "B");
    edit(
        &r,
        ClipEdit::ChangePattern {
            clip: second,
            pattern: Some(b),
        },
    );
    assert_eq!(held(&r, 0), [h(2, 4, 0, "B"), h(8, 1, 0, "B")]);
    assert_eq!(labels(&r, 0), ["B"], "A lost its last clip");
    edit(
        &r,
        ClipEdit::ChangePattern {
            clip: second,
            pattern: None,
        },
    );
    assert_eq!(held(&r, 0), [h(2, 4, 0, "B"), h(8, 1, 0, "A")]);
    let t = r.session.timeline();
    let a = pattern(&r, 0, "A");
    let a = t.tracks[0].patterns.iter().find(|p| p.id == a).unwrap();
    assert_eq!(a.length, 4 * B);
}

#[test]
fn a_clip_is_refused_another_tracks_pattern_and_ids_that_name_nothing() {
    let r = rig();
    let (melody, drums) = (clip(&r, 0, 0), pattern(&r, 1, "A"));
    for e in [
        ClipEdit::ChangePattern {
            clip: melody,
            pattern: Some(drums),
        },
        ClipEdit::Delete { clip: drums },
        ClipEdit::Delete { clip: 0 },
        ClipEdit::Rename {
            pattern: melody,
            label: "B".into(),
        },
        ClipEdit::Add {
            track: 9,
            start: 0,
            length: B,
        },
        ClipEdit::Add {
            track: 0,
            start: 1,
            length: B,
        },
        ClipEdit::Add {
            track: 0,
            start: 0,
            length: 0,
        },
        ClipEdit::Add {
            track: 0,
            start: SONG_END,
            length: B,
        },
        ClipEdit::SetLoop {
            start: 2 * B,
            end: B,
        },
        ClipEdit::SetLoop {
            start: 0,
            end: B / 2,
        },
    ] {
        assert!(r.session.edit_clips(&e).is_err(), "{e:?}");
    }
    assert!(r.session.history().0.is_none());
}

#[test]
fn a_pattern_is_renamed_to_a_name_no_other_has() {
    let r = one_clip();
    add(&r, 0, 8, 1);
    let b = pattern(&r, 0, "B");
    let rename = |label: &str| {
        r.session.edit_clips(&ClipEdit::Rename {
            pattern: b,
            label: label.into(),
        })
    };
    for bad in ["a", "  ", "New"] {
        assert!(rename(bad).is_err(), "{bad:?}");
    }
    let before = r.session.history().0;
    rename(" B ").unwrap();
    assert_eq!(r.session.history().0, before, "unchanged is no step");
    rename("Chorus").unwrap();
    assert_eq!(labels(&r, 0), ["A", "Chorus"]);
}

#[test]
fn the_loop_region_is_set_and_setting_it_again_is_no_step() {
    let r = melody_rig();
    let set = ClipEdit::SetLoop {
        start: 8 * B,
        end: 12 * B,
    };
    edit(&r, set.clone());
    let t = r.session.timeline();
    assert_eq!((t.loop_start, t.loop_end), (8 * B, 12 * B));
    assert_eq!(r.session.plan().region, Some((128, 192)));
    edit(&r, set);
    r.session.undo().unwrap();
    assert_eq!(r.session.timeline().loop_end, B);
    assert!(r.session.history().0.is_none());
}

/// One melody track whose clip plays an eight-bar pattern, its clip
/// selected, with a held and nudged note on page 1.
fn eight_bars() -> (Rig, u64) {
    let r = melody_rig();
    let c = clip(&r, 0, 0);
    r.session.select_clip(Some(c)).unwrap();
    let mut t = r.session.tracker();
    t.tracks[0].length = 128;
    for s in &mut t.tracks[0].steps {
        *s = Default::default();
    }
    t.tracks[0].steps[3].on = true;
    t.tracks[0].steps[3].hold = 16;
    t.tracks[0].steps[3].nudge = 7;
    r.session.set_tracker(t).unwrap();
    (r, c)
}

fn notes_of(r: &Rig) -> Vec<crate::tracker::Note> {
    r.session.tracker().tracks[0].notes.clone()
}

#[test]
fn an_edit_on_page_2_leaves_page_1_alone() {
    let (r, _) = eight_bars();
    let before = notes_of(&r);
    let t = r.session.show_page(64);
    assert_eq!((t.tracks[0].first, t.tracks[0].length), (64, 128));
    assert!(t.tracks[0].steps.iter().all(|s| !s.on));
    let mut next = t.clone();
    next.tracks[0].steps[0].on = true;
    let now = r.session.set_tracker(next).unwrap();
    assert!(now.tracks[0].steps[0].on);
    let after = notes_of(&r);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(&after[..before.len()], &before[..]);
    assert_eq!(after.last().unwrap().start, 64 * 240);
    let back = r.session.show_page(0);
    assert!(back.tracks[0].steps[3].on && !back.tracks[0].steps[0].on);
}

#[test]
fn steps_sent_for_a_page_no_longer_shown_are_dropped() {
    let (r, _) = eight_bars();
    let mut stale = r.session.tracker();
    stale.tracks[0].steps[0].on = true;
    r.session.show_page(64);
    let before = notes_of(&r);
    let now = r.session.set_tracker(stale).unwrap();
    assert_eq!(notes_of(&r), before);
    assert_eq!(now.tracks[0].first, 64);
    assert!(now.tracks[0].steps.iter().all(|s| !s.on));
}

#[test]
fn a_page_goes_with_its_pattern_and_within_its_length() {
    let (r, c) = eight_bars();
    assert_eq!(
        r.session.show_page(500).tracks[0].first,
        64,
        "the last page"
    );
    let mut t = r.session.tracker();
    t.tracks[0].length = 48;
    assert_eq!(r.session.set_tracker(t).unwrap().tracks[0].first, 0);
    r.session.show_page(64);
    r.session.select_clip(None).unwrap();
    r.session.select_clip(Some(c)).unwrap();
    assert_eq!(r.session.tracker().tracks[0].first, 0);
}

#[test]
fn edits_count_bars_from_the_patterns_start() {
    use crate::tracker::Edit;
    let (r, _) = eight_bars();
    let bar = 16 * 240;
    let mut t = r.session.show_page(64);
    // Bar 6 of 8.
    t.tracks[0].steps[16].on = true;
    t.tracks[0].steps[16].pitch = 2;
    r.session.set_tracker(t).unwrap();
    // The page shown is the first, so no edit leans on the one shown.
    r.session.show_page(0);
    let starts =
        |r: &Rig| -> Vec<(u32, i8)> { notes_of(r).iter().map(|n| (n.start, n.pitch)).collect() };
    let base = starts(&r);
    let sixth = (5 * bar, 2);
    assert_eq!(base.last(), Some(&sixth));
    let run = |e: Edit| {
        r.session.edit_tracker(0, &e).unwrap();
        let got = starts(&r);
        r.session.undo().unwrap();
        got
    };
    assert_eq!(run(Edit::ClearBar { bar: 5 }), base[..1]);
    assert_eq!(
        run(Edit::Transpose {
            semis: 3,
            bar: Some(5)
        }),
        [base[0], (5 * bar, 5)]
    );
    let pasted = vec![
        crate::tracker::Step {
            on: true,
            ..Default::default()
        };
        1
    ];
    assert_eq!(
        run(Edit::PasteBar {
            bar: 5,
            steps: pasted
        }),
        [base[0], (5 * bar, 0)]
    );
    let repeated = run(Edit::RepeatBar { from: 5 });
    assert_eq!(repeated.len(), 8);
    assert!(repeated
        .iter()
        .enumerate()
        .all(|(k, n)| *n == (k as u32 * bar, 2)));
    let rotated = run(Edit::Rotate { by: 16 });
    assert_eq!(rotated, [(bar + base[0].0, 0), (6 * bar, 2)]);
    let doubled = run(Edit::Duplicate);
    assert_eq!(doubled.len(), 4);
    assert_eq!(doubled[3], (13 * bar, 2));
    assert_eq!(r.session.tracker().tracks[0].length, 128);
}

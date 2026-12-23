//! Label or Preview (epic 64, story j): what a track's clips draw is kept as
//! mute is, saved and never an edit, and the notes are read a pattern at a
//! time, again only when they change.

use crate::session_tests::{melody_rig as rig, Rig};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("shard-preview-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("preview.shard")
}

fn previews(r: &Rig) -> Vec<bool> {
    r.session
        .timeline()
        .tracks
        .iter()
        .map(|t| t.preview)
        .collect()
}

/// The first pattern of track `track`: its id and revision.
fn pattern(r: &Rig, track: usize) -> (u64, u32) {
    let p = &r.session.timeline().tracks[track].patterns[0];
    (p.id, p.rev)
}

fn switch_step(r: &Rig, step: usize, pitch: i8, on: bool) {
    let mut next = r.session.tracker();
    next.tracks[0].steps[step].on = on;
    next.tracks[0].steps[step].pitch = pitch;
    r.session.set_tracker(next).unwrap();
}

#[test]
fn the_choice_is_saved_and_reopened_and_is_no_undo_step() {
    let path = temp("round-trip");
    let a = rig();
    a.session.add_track(true).unwrap();
    a.session.save(&path).unwrap();
    let history = a.session.history_labels();
    let tracks = previews(&a).len();
    assert_eq!(previews(&a), vec![false; tracks], "a new track is Label");

    a.session.set_preview(0, true).unwrap();
    a.session.set_preview(tracks - 1, true).unwrap();
    assert_eq!(a.session.history_labels(), history, "a choice made a step");
    assert!(
        !a.session.is_unsaved(),
        "a choice marked the session unsaved"
    );
    assert!(a.session.set_preview(tracks, true).is_err());
    // Undo steps the document, not the choice.
    assert!(a.session.undo().unwrap().is_some());
    a.session.redo().unwrap();
    let mut chosen = vec![false; tracks];
    chosen[0] = true;
    chosen[tracks - 1] = true;
    assert_eq!(previews(&a), chosen);
    a.session.save(&path).unwrap();

    let b = rig();
    let report = b.session.open(&path).unwrap();
    assert!(report.unknown.is_empty(), "{:?}", report.unknown);
    assert_eq!(previews(&b), chosen);
    assert!(!b.session.is_unsaved());

    // Back to Label, the file says nothing about it, as an older one did.
    b.session.set_preview(0, false).unwrap();
    b.session.set_preview(tracks - 1, false).unwrap();
    b.session.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains(".preview"), "Label wrote a value");
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

#[test]
fn an_old_file_opens_with_every_track_on_label() {
    let r = rig();
    r.session.set_preview(0, true).unwrap();
    let old = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/format-2/trip-hop-acid.shard");
    r.session.open(&old).unwrap();
    let all = previews(&r);
    assert_eq!(all, vec![false; all.len()]);
    assert!(!r.session.snapshot().unwrap().contains(".preview"));
}

#[test]
fn the_revision_changes_with_what_is_drawn_and_only_then() {
    let r = rig();
    assert_eq!(pattern(&r, 0).1, 0, "a track on Label has none");
    // From an empty pattern.
    let mut next = r.session.tracker();
    next.tracks[0].steps.iter_mut().for_each(|s| s.on = false);
    r.session.set_tracker(next).unwrap();
    r.session.set_preview(0, true).unwrap();
    let (id, empty) = pattern(&r, 0);
    assert!(r.session.pattern_notes(id).unwrap().notes.is_empty());

    switch_step(&r, 4, 7, true);
    let (_, one) = pattern(&r, 0);
    assert_ne!(one, empty);
    let drawn = r.session.pattern_notes(id).unwrap();
    assert_eq!(drawn.notes, vec![(4 * 240, 0, 7, 0)]);
    assert!(!drawn.drums);
    assert_eq!(drawn.length, 16 * 240);

    // A fader and a mute draw nothing new.
    let mut next = r.session.tracker();
    next.tracks[0].gain = 0.5;
    r.session.set_tracker(next).unwrap();
    r.session.set_mute(0, true).unwrap();
    assert_eq!(pattern(&r, 0).1, one);

    // A step switched off keeps its words and draws nothing.
    switch_step(&r, 4, 7, false);
    assert_eq!(pattern(&r, 0).1, empty);
    r.session.undo().unwrap();
    assert_eq!(pattern(&r, 0).1, one);
    assert!(r.session.pattern_notes(id + 9999).is_err());
}

#[test]
fn a_kits_hits_are_drawn_by_lane() {
    let r = rig();
    let at = r.session.add_track(true).unwrap();
    r.session.set_preview(at, true).unwrap();
    let mut next = r.session.tracker();
    next.tracks[at].drums.as_mut().unwrap().lanes[2].hits[8] = 100;
    r.session.set_tracker(next).unwrap();
    let drawn = r.session.pattern_notes(pattern(&r, at).0).unwrap();
    assert!(drawn.drums);
    assert_eq!(drawn.lanes, 4);
    assert_eq!(
        drawn.notes.iter().map(|n| (n.0, n.3)).collect::<Vec<_>>(),
        vec![(8 * 240, 2)]
    );
}

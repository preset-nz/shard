//! Opening an older file (epic 63, story 4): every saved session that opened
//! before opens now and gives the same tracker, and the file on disk is left
//! as it was.
//!
//! The oracle is main's own reader, copied here as `legacy_tracker`: it reads
//! the raw file as steps and beats, which `step` and `beat` still being
//! declared allows. The upgrade, `Session::open` and the new reader must all
//! give what it gives. `SHARD_SAVED_SESSIONS=<dir>` points the same check at
//! a folder of copies, such as `~/Documents/preset.nz/Shard/` (copy it first;
//! nothing here writes to it).

use std::path::{Path, PathBuf};

use rhizome_core::{Node, Tree, Value};
use rhizome_pom::{Document, MemoryStore};
use shard_dsp::steps::STEPS;

use crate::object_model::{self as om, Shard};
use crate::session_tests::rig;
use crate::tracker::{Kit, KitLane, Step, Track, Tracker};

fn registry() -> std::sync::Arc<rhizome_core::Registry> {
    Document::<Shard>::new(MemoryStore::default())
        .unwrap()
        .tree()
        .registry()
        .clone()
}

fn int(n: &Node<'_>, key: &str) -> i64 {
    match n.value(key) {
        Some(Value::Int(v)) => v,
        _ => 0,
    }
}

fn float(n: &Node<'_>, key: &str) -> f32 {
    match n.value(key) {
        Some(Value::Float(v)) => v as f32,
        Some(Value::Int(v)) => v as f32,
        _ => 0.0,
    }
}

fn text(n: &Node<'_>, key: &str) -> String {
    match n.value(key) {
        Some(Value::Text(s) | Value::Choice(s)) => s,
        _ => String::new(),
    }
}

/// Main's `read_tracker`, as it was before notes: steps and beats read
/// straight. Sidechains and patches are left as the caller sets them.
fn legacy_tracker(arr: Node<'_>) -> Tracker {
    let tracks = arr
        .order(om::TRACKS)
        .iter()
        .map(|&t| {
            if t.type_name() == om::DRUMS {
                let kit = Kit {
                    on: t.value("drums.on") == Some(Value::Bool(true)),
                    tune: float(&t, "drums.tune"),
                    decay: float(&t, "drums.decay"),
                    lanes: om::lanes(t)
                        .into_iter()
                        .map(|l| {
                            let mut hits = vec![0; STEPS];
                            for b in l.children().filter(|c| c.type_name() == om::BEAT) {
                                let Some(n) = om::step_number(&b) else {
                                    continue;
                                };
                                hits[n - 1] = int(&b, om::BEAT_VELOCITY) as u8;
                            }
                            KitLane {
                                label: text(&l, om::LANE_LABEL),
                                kind: text(&l, om::LANE_KIND),
                                hits,
                                material: None,
                            }
                        })
                        .collect(),
                };
                return Track {
                    length: int(&t, "drums.length") as u32,
                    gain: float(&t, "drums.gain"),
                    label: text(&t, om::DRUMS_LABEL).trim().to_string(),
                    drums: Some(kit),
                    ..Track::blank()
                };
            }
            let mut steps = vec![Step::default(); STEPS];
            for s in t.children().filter(|c| c.type_name() == om::STEP) {
                let Some(n) = om::step_number(&s) else {
                    continue;
                };
                steps[n - 1] = Step {
                    on: s.value("step.on") == Some(Value::Bool(true)),
                    pitch: int(&s, "step.pitch") as i8,
                    hold: int(&s, "step.hold") as u8,
                    velocity: int(&s, "step.velocity") as u8,
                    nudge: int(&s, "step.nudge") as i8,
                };
            }
            Track {
                length: int(&t, "track.length") as u32,
                gain: float(&t, om::TRACK_GAIN),
                patch: None,
                label: text(&t, om::TRACK_LABEL).trim().to_string(),
                steps,
                drums: None,
                ..Track::default()
            }
        })
        .collect();
    Tracker {
        tempo: float(&arr, "arrangement.tempo"),
        swing: float(&arr, "arrangement.swing"),
        tracks,
    }
}

/// The tracker as the session holds it, with what the legacy reader leaves
/// alone (who plays and who ducks) taken out.
fn plain(mut t: Tracker) -> Tracker {
    for track in &mut t.tracks {
        track.patch = None;
        track.duck = Default::default();
        // The legacy reader knows steps only; the notes are the new truth.
        track.notes.clear();
    }
    t
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shard-upgrade-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// What opening `path` is held to: the raw file read as steps, the upgraded
/// file read as notes, and the file as saved and opened again, all the same
/// tracker. Answers (issues before, issues after).
fn holds(path: &Path) -> Option<(usize, usize)> {
    let raw = std::fs::read_to_string(path).unwrap();
    let Ok((tree, before)) = Tree::load(&raw, registry()) else {
        return None;
    };
    for i in before.issues.iter().take(3) {
        println!("  before: {i}");
    }
    let arr = om::arrangement_node(&tree)?;
    let legacy = legacy_tracker(arr);

    let a = rig();
    let report = a
        .session
        .open(path)
        .unwrap_or_else(|e| panic!("{path:?}: {e}"));
    // The notes the file holds play what its steps and grids give.
    crate::tracker::oracle::assert_notes_play_as_steps_did(&a.session.tracker());
    assert_eq!(
        plain(a.session.tracker()),
        legacy,
        "{path:?} opens as it was"
    );
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        raw,
        "{path:?} on disk is as it was"
    );
    assert!(!a.session.is_unsaved(), "{path:?} is not marked unsaved");
    assert_eq!(
        report.upgraded,
        om::arrangement_node(&tree).is_some()
            && arr.value(om::ARRANGEMENT_FORMAT) != Some(Value::Int(om::FORMAT)),
    );

    // Upgraded twice, the same text: nothing in the upgrade is random.
    assert_eq!(
        crate::upgrade::upgrade(&raw).unwrap(),
        crate::upgrade::upgrade(&raw).unwrap(),
        "{path:?} upgrades the same way twice"
    );

    // Saved and opened again, still the same, and at the new format.
    let dir = temp(&format!("{:x}", raw.len()));
    let out = dir.join("again.shard");
    a.session.save(&out).unwrap();
    let saved = std::fs::read_to_string(&out).unwrap();
    assert!(!saved.contains("\"type\": \"step\"") && !saved.contains("\"type\": \"beat\""));
    let c = rig();
    let again = c.session.open(&out).unwrap();
    assert!(!again.upgraded, "a saved file is already current");
    assert!(
        again.unknown.len() <= before.issues.len(),
        "{path:?} saved: {:?}",
        again.unknown
    );
    assert_eq!(
        plain(c.session.tracker()),
        legacy,
        "{path:?} saved and reopened"
    );
    c.session.save(&dir.join("third.shard")).unwrap();
    assert_eq!(
        saved,
        std::fs::read_to_string(dir.join("third.shard")).unwrap(),
        "saving again changes nothing"
    );
    std::fs::remove_dir_all(&dir).ok();
    Some((before.issues.len(), report.unknown.len()))
}

#[test]
fn every_tracked_session_opens_as_it_did() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for file in [
        "evals/agent/references/ambient-chillout-afterparty.shard",
        "evals/agent/references/grim-industrial-1990.shard",
        "sketches/layering/drone-industrial.shard",
        "sketches/layering/drone-three-layers.shard",
        "sketches/layering/drums-layered.shard",
        "src-tauri/tests/fixtures/trip-hop-acid.shard",
    ] {
        let (before, after) = holds(&root.join(file)).unwrap_or_else(|| panic!("{file} loads"));
        assert_eq!((before, after), (0, 0), "{file} opens with no issues");
    }
}

/// `SHARD_SAVED_SESSIONS=<dir of copies> cargo test saved_sessions -- --nocapture`
#[test]
fn saved_sessions_open_as_they_did() {
    let Ok(dir) = std::env::var("SHARD_SAVED_SESSIONS") else {
        return;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "shard"))
        .collect();
    files.sort();
    for f in files {
        match holds(&f) {
            Some((before, after)) => {
                println!(
                    "ok      {} (issues {before} before, {after} after)",
                    f.display()
                );
                assert!(after <= before, "{f:?}: the upgrade adds issues");
            }
            None => println!("skipped {} (did not open before)", f.display()),
        }
    }
}

#[test]
fn a_file_from_a_newer_shard_is_refused_and_changes_nothing() {
    let dir = temp("newer");
    let path = dir.join("newer.shard");
    let r = rig();
    r.session.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("\"arrangement.format\": 2"),
        "a new session is at 2"
    );
    std::fs::write(
        &path,
        text.replace("\"arrangement.format\": 2", "\"arrangement.format\": 3"),
    )
    .unwrap();
    let before = r.session.read(|d| d.tree().serialise());
    let e = r.session.open(&path).unwrap_err();
    assert!(e.contains("newer Shard"), "{e}");
    assert_eq!(r.session.read(|d| d.tree().serialise()), before);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_current_file_is_not_reported_upgraded() {
    let dir = temp("current");
    let path = dir.join("current.shard");
    let r = rig();
    r.session.save(&path).unwrap();
    let report = rig().session.open(&path).unwrap();
    assert!(!report.upgraded);
    std::fs::remove_dir_all(&dir).ok();
}

/// Every note in the drums track's pattern, and how many of them name a lane
/// that is no longer there.
fn hits(r: &crate::session_tests::Rig) -> (usize, usize) {
    r.session.read(|d| {
        let tree = d.tree();
        let drums = om::tracks(tree)[1];
        let notes = om::notes::pattern_of(drums).unwrap();
        let all: Vec<_> = notes
            .children()
            .filter(|n| n.type_name() == om::NOTE)
            .collect();
        let dangling = all
            .iter()
            .filter(|n| n.resolve(om::NOTE_LANE).is_none())
            .count();
        (all.len(), dangling)
    })
}

#[test]
fn remove_lane_takes_its_hits_in_the_same_undo_step() {
    let r = rig();
    let (all, dangling) = hits(&r);
    assert!(all > 0 && dangling == 0);
    let on_first = r.session.tracker().tracks[1].drums.as_ref().unwrap().lanes[0]
        .hits
        .iter()
        .filter(|h| **h != 0)
        .count();
    assert!(on_first > 0, "the first lane has hits to lose");
    r.session.remove_lane(1, 0).unwrap();
    assert_eq!(
        hits(&r),
        (all - on_first, 0),
        "its hits went, none left dangling"
    );
    r.session.undo().unwrap();
    assert_eq!(
        hits(&r),
        (all, 0),
        "one Undo brings the lane and its hits back"
    );
    assert_eq!(
        r.session.tracker().tracks[1].drums.as_ref().unwrap().lanes[0]
            .hits
            .iter()
            .filter(|h| **h != 0)
            .count(),
        on_first
    );
}

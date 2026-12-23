//! Opening an older file (epic 63, story 4): every saved session that opened
//! before opens now and gives the same tracker, and the file on disk is left
//! as it was.
//!
//! The oracle is main's own reader as it was before notes, written here as
//! `legacy_tracker` on the raw JSON: steps and beats read straight, with the
//! old kinds' defaults for what a record leaves out. The kinds themselves
//! are gone from the object model (story 6), so the files it reads are
//! copies of the six tracked sessions as they were in format 1, kept in
//! `tests/fixtures/format-1/`. The upgrade, `Session::open` and the new
//! reader must all give what it gives. `SHARD_SAVED_SESSIONS=<dir>` points the
//! same check at a folder of copies, such as `~/Documents/preset.nz/Shard/`
//! (copy it first; nothing here writes to it).

use std::path::{Path, PathBuf};

use serde_json::Value as Json;
use shard_dsp::schedule::{Event, TICKS_PER_STEP};
use shard_dsp::steps::STEPS;

use crate::object_model as om;
use crate::session_tests::rig;
use crate::tracker::{Kit, KitLane, Step, Track, Tracker};

/// The records of `doc`, a file's JSON.
fn records(doc: &Json) -> &[Json] {
    doc["nodes"].as_array().map_or(&[], Vec::as_slice)
}

fn by_id<'a>(doc: &'a Json, id: &str) -> Option<&'a Json> {
    records(doc).iter().find(|n| n["id"] == id)
}

/// A record's value, or none when it left it at its default.
fn raw<'a>(n: &'a Json, key: &str) -> Option<&'a Json> {
    n["values"].get(key)
}

fn int(n: &Json, key: &str, default: i64) -> i64 {
    raw(n, key).and_then(Json::as_i64).unwrap_or(default)
}

fn float(n: &Json, key: &str, default: f32) -> f32 {
    raw(n, key)
        .and_then(Json::as_f64)
        .map_or(default, |v| v as f32)
}

fn text(n: &Json, key: &str, default: &str) -> String {
    raw(n, key)
        .and_then(Json::as_str)
        .unwrap_or(default)
        .to_string()
}

/// The records directly under `parent`'s path, of `kind`, with the step
/// number their name gives.
fn cells<'a>(doc: &'a Json, parent: &Json, kind: &str) -> Vec<(usize, &'a Json)> {
    let path = parent["path"].as_str().unwrap_or_default();
    records(doc)
        .iter()
        .filter(|n| n["type"] == kind)
        .filter_map(|n| {
            let p = n["path"].as_str()?;
            let name = p.strip_prefix(path)?.strip_prefix('/')?;
            let k: usize = name.parse().ok().filter(|k| (1..=STEPS).contains(k))?;
            Some((k, n))
        })
        .collect()
}

/// Main's `read_tracker`, as it was before notes: steps and beats read
/// straight off the raw file. Sidechains and patches are left as the caller
/// sets them.
fn legacy_tracker(doc: &Json) -> Option<Tracker> {
    let arr = records(doc).iter().find(|n| n["type"] == "arrangement")?;
    let order = |n: &Json, name: &str| -> Vec<String> {
        n["orders"][name]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    let default = Track::default();
    let kit = Kit::default();
    let tracks = order(arr, "tracks")
        .iter()
        .filter_map(|id| by_id(doc, id))
        .map(|t| {
            if t["type"] == "drums" {
                let lanes = order(t, "lanes")
                    .iter()
                    .filter_map(|id| by_id(doc, id))
                    .map(|l| {
                        let mut hits = vec![0; STEPS];
                        for (n, b) in cells(doc, l, "beat") {
                            hits[n - 1] = int(b, "beat.velocity", 127) as u8;
                        }
                        KitLane {
                            label: text(l, "lane.label", ""),
                            kind: text(l, "lane.kind", "kick"),
                            hits,
                            material: None,
                        }
                    })
                    .collect();
                return Track {
                    length: int(t, "drums.length", i64::from(default.length)) as u32,
                    gain: float(t, "drums.gain", default.gain),
                    label: text(t, "drums.label", "").trim().to_string(),
                    drums: Some(Kit {
                        on: raw(t, "drums.on").and_then(Json::as_bool).unwrap_or(false),
                        tune: float(t, "drums.tune", kit.tune),
                        decay: float(t, "drums.decay", kit.decay),
                        lanes,
                    }),
                    ..Track::blank()
                };
            }
            let mut steps = vec![Step::default(); STEPS];
            for (n, s) in cells(doc, t, "step") {
                let blank = Step::default();
                steps[n - 1] = Step {
                    on: raw(s, "step.on").and_then(Json::as_bool).unwrap_or(false),
                    pitch: int(s, "step.pitch", 0) as i8,
                    hold: int(s, "step.hold", 0) as u8,
                    velocity: int(s, "step.velocity", i64::from(blank.velocity)) as u8,
                    nudge: int(s, "step.nudge", 0) as i8,
                };
            }
            Track {
                length: int(t, "track.length", i64::from(default.length)) as u32,
                gain: float(t, "track.gain", default.gain),
                patch: None,
                label: text(t, "track.label", "").trim().to_string(),
                steps,
                drums: None,
                ..Track::default()
            }
        })
        .collect();
    Some(Tracker {
        tempo: float(arr, "arrangement.tempo", Tracker::default().tempo),
        swing: float(arr, "arrangement.swing", Tracker::default().swing),
        tracks,
    })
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
    t.unsung()
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shard-upgrade-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// What opening `path` is held to: the raw file read as steps, the upgraded
/// file read as notes, and the file as saved and opened again, all the same
/// tracker. Answers the issues opening it reports, or none for a file that
/// isn't a rhizome file with an arrangement.
fn holds(path: &Path) -> Option<usize> {
    let raw = std::fs::read_to_string(path).unwrap();
    let doc: Json = serde_json::from_str(&raw).ok()?;
    let legacy = legacy_tracker(&doc)?;
    let format = records(&doc)
        .iter()
        .find(|n| n["type"] == "arrangement")
        .map_or(1, |a| int(a, om::ARRANGEMENT_FORMAT, 1));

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
    assert_eq!(report.upgraded, format != om::FORMAT);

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
        again.unknown.len() <= report.unknown.len(),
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
    Some(report.unknown.len())
}

#[test]
fn every_tracked_session_opens_as_it_did() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for file in [
        "ambient-chillout-afterparty.shard",
        "grim-industrial-1990.shard",
        "drone-industrial.shard",
        "drone-three-layers.shard",
        "drums-layered.shard",
        "trip-hop-acid.shard",
    ] {
        let path = root.join("src-tauri/tests/fixtures/format-1").join(file);
        let after = holds(&path).unwrap_or_else(|| panic!("{file} loads"));
        assert_eq!(after, 0, "{file} opens with no issues");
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
            Some(issues) => println!("ok      {} ({issues} issues)", f.display()),
            None => println!("skipped {} (not a Shard file)", f.display()),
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
        text.contains("\"arrangement.format\": 3"),
        "a new session is at 3"
    );
    std::fs::write(
        &path,
        text.replace("\"arrangement.format\": 3", "\"arrangement.format\": 4"),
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
        let notes = om::notes::shown_pattern(drums).unwrap();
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

/// The tracked files are in format 2: the six that have a format-1 copy open
/// as it does.
#[test]
fn the_tracked_files_are_their_old_selves_in_the_new_shape() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in [
        "ambient-chillout-afterparty.shard",
        "grim-industrial-1990.shard",
        "drone-industrial.shard",
        "drone-three-layers.shard",
        "drums-layered.shard",
        "trip-hop-acid.shard",
    ] {
        let (a, b) = (rig(), rig());
        let was = a
            .session
            .open(&root.join("tests/fixtures/format-1").join(file))
            .unwrap();
        let now = b
            .session
            .open(&root.join("tests/fixtures/format-2").join(file))
            .unwrap();
        assert!(was.upgraded && now.upgraded, "{file}");
        assert!(now.unknown.is_empty(), "{file}: {:?}", now.unknown);
        // The patch's node id is fresh on every open; all else is the same.
        // So are the patterns' runtime ids.
        let (x, y) = (a.session.tracker(), b.session.tracker());
        assert_eq!(
            (x.tempo, x.swing, x.tracks.len()),
            (y.tempo, y.swing, y.tracks.len())
        );
        for (x, y) in x.tracks.iter().zip(&y.tracks) {
            assert_eq!(x.notes, y.notes, "{file}");
            assert_eq!(x.steps, y.steps, "{file}");
            assert_eq!(x.drums, y.drums, "{file}");
            assert_eq!((x.length, x.gain), (y.length, y.gain), "{file}");
            let song = |t: &Track| {
                let mut song = t.song.clone().unwrap_or_default();
                song.patterns.iter_mut().for_each(|p| p.id = None);
                song
            };
            assert_eq!(song(x), song(y), "{file}");
        }
    }
}

/// Every format-2 file upgrades to the same text twice, opens with no issues
/// and unmarked, plays the pattern it played, and saves as format 3.
#[test]
fn every_format_2_file_opens_as_patterns_and_clips() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format-2");
    let dir = temp("format-2");
    let mut files = 0;
    for path in std::fs::read_dir(root).unwrap().map(|e| e.unwrap().path()) {
        files += 1;
        let raw = std::fs::read_to_string(&path).unwrap();
        let up = crate::upgrade::upgrade(&raw).unwrap();
        assert_eq!(up, crate::upgrade::upgrade(&raw).unwrap(), "{path:?}");
        assert_eq!(crate::upgrade::upgrade(&up).unwrap(), up, "{path:?}");

        let a = rig();
        let report = a.session.open(&path).unwrap();
        assert!(report.upgraded && report.unknown.is_empty(), "{path:?}");
        assert!(!a.session.is_unsaved(), "{path:?}");
        assert!(a.session.history().0.is_none(), "{path:?}: no undo step");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        let tracker = a.session.tracker();
        for t in &tracker.tracks {
            // The clip repeating its pattern over the region is the pattern
            // going round, as it was.
            let slots = crate::tracker::IN_ORDER;
            let song = t.schedule(&slots);
            let region = a.voices.region().expect("a loop region");
            let end = region.1 as u32 * TICKS_PER_STEP;
            let pattern = t.pattern_schedule(&slots);
            if pattern.events.is_empty() {
                assert!(song.events.is_empty(), "{path:?}");
                continue;
            }
            assert_eq!(end % pattern.length, 0, "{path:?}");
            let round: Vec<_> = (0..end / pattern.length)
                .flat_map(|k| {
                    pattern.events.iter().map(move |e| Event {
                        tick: e.tick + k * pattern.length,
                        ..*e
                    })
                })
                .collect();
            assert_eq!(song.events, round, "{path:?}");
        }
        a.session.save(&dir.join("out.shard")).unwrap();
        let saved = std::fs::read_to_string(dir.join("out.shard")).unwrap();
        assert!(saved.contains("\"arrangement.format\": 3"));
        let b = rig();
        assert!(!b.session.open(&dir.join("out.shard")).unwrap().upgraded);
        b.session.save(&dir.join("again.shard")).unwrap();
        assert_eq!(
            saved,
            std::fs::read_to_string(dir.join("again.shard")).unwrap()
        );
    }
    assert_eq!(files, 7);
    std::fs::remove_dir_all(&dir).ok();
}

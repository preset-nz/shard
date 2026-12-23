//! Opening an older file (epic 63, story 4).
//!
//! rhizome's file carries only its own envelope version, drops any other
//! top-level key and has no migration hook, so Shard's version is a value on
//! the arrangement, `arrangement.format`: 1 for a file of steps and beats
//! (absent is 1), 2 for notes, 3 for patterns and clips. `upgrade` is text to
//! text, one step after another, run by
//! `MixedStore::read` before rhizome parses the file, and it only ever goes
//! forward. A file already at the current format comes back unchanged; one
//! above it is refused.
//!
//! At 1, each track gets one `pattern` holding its length, and one `note` for
//! each `step` or `beat` record:
//!
//! - a step becomes a note at (n − 1) × 240 ticks plus its nudge, in ticks at
//!   the file's tempo and held within `REACH`, as long as its hold in
//!   sixteenths, with its pitch and velocity. A step that was off stays, with
//!   `note.on` false;
//! - a beat becomes a note on its lane, named by a reference, at (n − 1) × 240;
//! - a value a record leaves out is the old kind's default, because rhizome
//!   doesn't write defaults: no `step.on` is off, no velocity is 127, no
//!   `track.length` is 16;
//! - the `step`, `beat`, `track.length` and `drums.length` entries go.
//!
//! At 2 (epic 64), every pattern is labelled "A", the arrangement gets a
//! `timeline` whose loop region starts at bar 1 and is as long as the longest
//! pattern (a bar at least), and every track with a pattern gets one `clip`
//! of it at the start, as long as the region.
//!
//! The ids are the dropped records': a note takes its step's or beat's, and
//! whatever is new takes one derived from its track's or the arrangement's.
//! Nothing is random, so opening a file twice gives the same text. The file
//! on disk is never written here.

use std::collections::{BTreeMap, BTreeSet};

use rhizome_core::NodeId;
use serde_json::{json, Map, Value};
use shard_dsp::schedule::{nudge_ticks, TICKS_PER_STEP};
use shard_dsp::steps::STEPS;

use crate::object_model::{BAR_TICKS, CLIP, FORMAT, NOTE, PATTERN, TIMELINE};
use crate::tracker::{Track, Tracker};

const FORMAT_KEY: &str = "arrangement.format";

/// `text` as the current format: unchanged when it already is, or when it
/// isn't a rhizome file with an arrangement (rhizome says what is wrong).
pub fn upgrade(text: &str) -> Result<String, String> {
    let Ok(mut doc) = serde_json::from_str::<Value>(text) else {
        return Ok(text.to_string());
    };
    let Some(nodes) = doc.get_mut("nodes").and_then(Value::as_array_mut) else {
        return Ok(text.to_string());
    };
    let Some(arr) = nodes.iter().find(|n| is(n, "arrangement")) else {
        return Ok(text.to_string());
    };
    let format = values(arr)
        .and_then(|v| v.get(FORMAT_KEY))
        .and_then(Value::as_i64)
        .unwrap_or(1);
    if format > FORMAT {
        return Err(format!(
            "this file is format {format}, made by a newer Shard than this one"
        ));
    }
    if format == FORMAT {
        return Ok(text.to_string());
    }
    if format < 2 {
        one_to_two(nodes);
    }
    two_to_three(nodes);
    nodes.sort_by(|a, b| path_of(a).cmp(&path_of(b)));
    let mut out = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(out)
}

/// Steps and beats to notes in one pattern a track.
fn one_to_two(nodes: &mut Vec<Value>) {
    let tempo = nodes
        .iter()
        .find(|n| is(n, "arrangement"))
        .and_then(values)
        .and_then(|v| v.get("arrangement.tempo"))
        .and_then(Value::as_f64)
        .map_or(Tracker::default().tempo, |t| t as f32);

    let mut used = ids_of(nodes);
    let by_path: BTreeMap<String, usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((path_of(n)?.to_string(), i)))
        .collect();

    // What each track's notes come from, in the order its grid shows them.
    let mut made: Vec<Value> = Vec::new();
    let tracks: Vec<usize> = (0..nodes.len())
        .filter(|&i| is(&nodes[i], "track") || is(&nodes[i], "drums"))
        .collect();
    for t in tracks {
        let track = &nodes[t];
        let drums = is(track, "drums");
        let track_path = path_of(track).unwrap_or_default().to_string();
        let length = values(track)
            .and_then(|v| {
                v.get(if drums {
                    "drums.length"
                } else {
                    "track.length"
                })
            })
            .and_then(Value::as_i64)
            .unwrap_or(i64::from(Track::default().length));
        let pattern_path = format!("{track_path}/{PATTERN}");
        let pattern_id = mint(track, &mut used);
        made.push(json!({
            "path": pattern_path,
            "id": pattern_id.to_string(),
            "type": PATTERN,
            "values": { "pattern.length": length * i64::from(TICKS_PER_STEP) },
        }));

        // Each cell of this track, by step number then lane place.
        let lane_place: BTreeMap<&str, usize> = nodes
            .iter()
            .filter(|n| is(n, "lane") && parent_of(n) == Some(track_path.as_str()))
            .filter_map(|n| path_of(n))
            .enumerate()
            .map(|(i, p)| (p, i))
            .collect();
        let mut cells: Vec<(usize, usize, &Value)> = Vec::new();
        for n in nodes.iter() {
            let (kind, owner) = (kind_of(n), parent_of(n));
            let owner_ok = if drums {
                kind == "beat" && owner.is_some_and(|o| lane_place.contains_key(o))
            } else {
                kind == "step" && owner == Some(track_path.as_str())
            };
            if !owner_ok {
                continue;
            }
            let Some(step) = step_number(n) else { continue };
            let lane = owner.and_then(|o| lane_place.get(o)).copied().unwrap_or(0);
            cells.push((step, lane, n));
        }
        cells.sort_by_key(|(step, lane, _)| (*step, *lane));

        for (i, (step, _, cell)) in cells.into_iter().enumerate() {
            let name = if i == 0 {
                NOTE.to_string()
            } else {
                format!("{NOTE}-{}", i + 1)
            };
            let v = values(cell);
            let get = |k: &str| v.and_then(|v| v.get(k));
            let at = (step as i64 - 1) * i64::from(TICKS_PER_STEP);
            let mut out = Map::new();
            let mut refs = Map::new();
            if drums {
                let lane = parent_of(cell).unwrap_or_default();
                let lane_id = by_path.get(lane).and_then(|&j| id_of(&nodes[j]));
                if let Some(id) = lane_id {
                    refs.insert(
                        "note.lane".into(),
                        json!({ "node": id.to_string(), "path": lane }),
                    );
                }
                if at != 0 {
                    out.insert("note.start".into(), json!(at));
                }
                // Anything else a beat holds is the note's now.
                for (k, val) in v.into_iter().flatten() {
                    if let Some(rest) = k.strip_prefix("beat.") {
                        out.insert(format!("note.{rest}"), val.clone());
                    }
                }
            } else {
                let on = get("step.on").and_then(Value::as_bool).unwrap_or(false);
                let nudge = get("step.nudge").and_then(Value::as_i64).unwrap_or(0);
                let start = (at + i64::from(nudge_ticks(nudge as i8, tempo))).max(0);
                let hold = get("step.hold").and_then(Value::as_i64).unwrap_or(0);
                if !on {
                    out.insert("note.on".into(), json!(false));
                }
                if start != 0 {
                    out.insert("note.start".into(), json!(start));
                }
                if hold != 0 {
                    out.insert(
                        "note.length".into(),
                        json!(hold * i64::from(TICKS_PER_STEP)),
                    );
                }
                if let Some(p) = get("step.pitch").filter(|p| p.as_i64() != Some(0)) {
                    out.insert("note.pitch".into(), p.clone());
                }
                if let Some(vel) = get("step.velocity") {
                    out.insert("note.velocity".into(), vel.clone());
                }
            }
            let mut rec = json!({
                "path": format!("{pattern_path}/{name}"),
                "id": cell.get("id").cloned().unwrap_or(Value::Null),
                "type": NOTE,
            });
            if !out.is_empty() {
                rec["values"] = Value::Object(out);
            }
            if !refs.is_empty() {
                rec["refs"] = Value::Object(refs);
            }
            made.push(rec);
        }
    }

    nodes.retain(|n| !matches!(kind_of(n), "step" | "beat"));
    for n in nodes.iter_mut() {
        if is(n, "track") || is(n, "drums") {
            if let Some(v) = n.get_mut("values").and_then(Value::as_object_mut) {
                v.remove("track.length");
                v.remove("drums.length");
                if v.is_empty() {
                    n.as_object_mut().map(|o| o.remove("values"));
                }
            }
        } else if is(n, "arrangement") {
            set_value(n, FORMAT_KEY, json!(2));
        }
    }
    nodes.extend(made);
}

/// Patterns labelled, a timeline, and a clip a track.
fn two_to_three(nodes: &mut Vec<Value>) {
    let mut used = ids_of(nodes);
    let bar = i64::from(BAR_TICKS);
    let default_length = i64::from(Track::default().length * TICKS_PER_STEP);
    let longest = nodes
        .iter()
        .filter(|n| is(n, PATTERN))
        .map(|p| {
            values(p)
                .and_then(|v| v.get("pattern.length"))
                .and_then(Value::as_i64)
                .unwrap_or(default_length)
        })
        .max()
        .unwrap_or(0);
    // Whole bars, one at least.
    let region = (longest.max(1) + bar - 1) / bar * bar;

    let mut made = Vec::new();
    if let Some(arr) = nodes.iter().find(|n| is(n, "arrangement")) {
        let mut timeline = json!({
            "path": format!("{}/{TIMELINE}", path_of(arr).unwrap_or_default()),
            "id": mint(arr, &mut used).to_string(),
            "type": TIMELINE,
        });
        if region != bar {
            set_value(&mut timeline, "timeline.loop-end", json!(region));
        }
        made.push(timeline);
    }
    for track in nodes.iter().filter(|n| is(n, "track") || is(n, "drums")) {
        let track_path = path_of(track).unwrap_or_default();
        let Some(pattern) = nodes
            .iter()
            .find(|n| is(n, PATTERN) && parent_of(n) == Some(track_path))
        else {
            continue;
        };
        let mut clip = json!({
            "path": format!("{track_path}/{CLIP}"),
            "id": mint(track, &mut used).to_string(),
            "type": CLIP,
            "refs": { "clip.pattern": {
                "node": pattern.get("id").cloned().unwrap_or(Value::Null),
                "path": path_of(pattern),
            } },
        });
        if region != bar {
            set_value(&mut clip, "clip.length", json!(region));
        }
        made.push(clip);
    }

    for n in nodes.iter_mut() {
        if is(n, PATTERN) {
            set_value(n, "pattern.label", json!("A"));
        } else if is(n, "arrangement") {
            set_value(n, FORMAT_KEY, json!(FORMAT));
        }
    }
    nodes.extend(made);
}

fn set_value(n: &mut Value, key: &str, value: Value) {
    if let Some(o) = n.as_object_mut() {
        o.entry("values").or_insert_with(|| json!({}))[key] = value;
    }
}

fn ids_of(nodes: &[Value]) -> BTreeSet<u128> {
    nodes
        .iter()
        .filter_map(id_of)
        .map(NodeId::as_u128)
        .collect()
}

fn kind_of(n: &Value) -> &str {
    n.get("type").and_then(Value::as_str).unwrap_or_default()
}

fn is(n: &Value, kind: &str) -> bool {
    kind_of(n) == kind
}

fn values(n: &Value) -> Option<&Map<String, Value>> {
    n.get("values").and_then(Value::as_object)
}

fn path_of(n: &Value) -> Option<&str> {
    n.get("path").and_then(Value::as_str)
}

fn id_of(n: &Value) -> Option<NodeId> {
    n.get("id").and_then(Value::as_str)?.parse().ok()
}

fn parent_of(n: &Value) -> Option<&str> {
    path_of(n)?.rsplit_once('/').map(|(p, _)| p)
}

/// The step number a step or beat record is named by, 1 to `STEPS`.
fn step_number(n: &Value) -> Option<usize> {
    path_of(n)?
        .rsplit_once('/')?
        .1
        .parse::<usize>()
        .ok()
        .filter(|k| (1..=STEPS).contains(k))
}

/// An id no record in the file has: the track's, plus one, until it's free.
fn mint(track: &Value, used: &mut BTreeSet<u128>) -> NodeId {
    let mut n = id_of(track).map_or(1, NodeId::as_u128);
    loop {
        n = n.wrapping_add(1);
        if used.insert(n) {
            return NodeId::from_u128(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhizome_core::{Tree, Value as V};
    use rhizome_pom::{Document, MemoryStore};

    use crate::object_model::{self as om, Shard};

    /// Ids of 26 characters, made up from a number.
    fn id(n: u128) -> String {
        NodeId::from_u128(n).to_string()
    }

    fn file(nodes: Vec<Value>) -> String {
        json!({ "rhizome": 1, "nodes": nodes }).to_string()
    }

    fn rec(path: &str, n: u128, kind: &str, values: Value) -> Value {
        json!({ "path": path, "id": id(n), "type": kind, "values": values })
    }

    /// A file of steps and beats, written by hand: tempo 100, a track of 8
    /// steps and a drums track of 32 with a snare lane.
    fn old() -> String {
        file(vec![
            json!({ "path": "/", "id": id(1), "type": "root" }),
            json!({ "path": "/arrangements", "id": id(2), "type": "category" }),
            json!({
                "path": "/arrangements/arrangement", "id": id(3), "type": "arrangement",
                "values": { "arrangement.tempo": 100.0 },
                "orders": { "tracks": [id(4), id(20)] },
            }),
            rec(
                "/arrangements/arrangement/track",
                4,
                "track",
                json!({ "track.length": 8 }),
            ),
            // Hold 3 and a nudge of -10 ms on step 2.
            rec(
                "/arrangements/arrangement/track/2",
                5,
                "step",
                json!({ "step.on": true, "step.hold": 3, "step.nudge": -10, "step.velocity": 90 }),
            ),
            // Off, with a pitch kept.
            rec(
                "/arrangements/arrangement/track/4",
                6,
                "step",
                json!({ "step.pitch": 5 }),
            ),
            // On with nothing else said: pitch 0, hold 0, velocity 127.
            rec(
                "/arrangements/arrangement/track/5",
                7,
                "step",
                json!({ "step.on": true }),
            ),
            {
                let mut d = rec(
                    "/arrangements/arrangement/drums",
                    20,
                    "drums",
                    json!({ "drums.on": true }),
                );
                d["orders"] = json!({ "lanes": [id(21), id(22)] });
                d
            },
            rec(
                "/arrangements/arrangement/drums/lane",
                21,
                "lane",
                json!({ "lane.kind": "kick" }),
            ),
            rec(
                "/arrangements/arrangement/drums/lane-2",
                22,
                "lane",
                json!({ "lane.kind": "snare" }),
            ),
            rec(
                "/arrangements/arrangement/drums/lane-2/3",
                23,
                "beat",
                json!({ "beat.velocity": 90 }),
            ),
            rec(
                "/arrangements/arrangement/drums/lane-2/1",
                24,
                "beat",
                json!({}),
            ),
        ])
    }

    fn records(text: &str) -> Vec<Value> {
        serde_json::from_str::<Value>(text).unwrap()["nodes"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn at<'a>(nodes: &'a [Value], path: &str) -> &'a Value {
        nodes
            .iter()
            .find(|n| path_of(n) == Some(path))
            .unwrap_or_else(|| panic!("no {path}"))
    }

    #[test]
    fn a_step_becomes_a_note_at_its_place_with_its_nudge_in_ticks() {
        let out = upgrade(&old()).unwrap();
        let nodes = records(&out);
        let track = "/arrangements/arrangement/track";
        assert_eq!(
            at(&nodes, &format!("{track}/pattern"))["values"]["pattern.length"],
            8 * 240
        );
        // Step 2: 240, and -10 ms at 100 bpm is -16 ticks.
        let n = at(&nodes, &format!("{track}/pattern/note"));
        assert_eq!(n["id"], id(5), "a note keeps its step's id");
        assert_eq!(n["values"]["note.start"], 240 - 16);
        assert_eq!(n["values"]["note.length"], 3 * 240);
        assert_eq!(n["values"]["note.velocity"], 90);
        assert!(n["values"].get("note.on").is_none(), "on is the default");
    }

    #[test]
    fn a_step_that_is_off_stays_as_a_silent_note() {
        let nodes = records(&upgrade(&old()).unwrap());
        let n = at(&nodes, "/arrangements/arrangement/track/pattern/note-2");
        assert_eq!(n["values"]["note.on"], false);
        assert_eq!(n["values"]["note.pitch"], 5);
        assert_eq!(n["values"]["note.start"], 3 * 240);
        // A value left out is the old kind's default.
        let d = at(&nodes, "/arrangements/arrangement/track/pattern/note-3");
        assert!(
            d["values"].get("note.velocity").is_none(),
            "127 is the default"
        );
        assert_eq!(d["values"]["note.start"], 4 * 240);
    }

    #[test]
    fn a_beat_becomes_a_note_naming_its_lane() {
        let nodes = records(&upgrade(&old()).unwrap());
        let drums = "/arrangements/arrangement/drums";
        // A drums track with no length is 16 long.
        assert_eq!(
            at(&nodes, &format!("{drums}/pattern"))["values"]["pattern.length"],
            16 * 240
        );
        let first = at(&nodes, &format!("{drums}/pattern/note"));
        assert_eq!(first["id"], id(24), "step 1 comes first");
        assert!(
            first["values"].is_null(),
            "step 1 at full velocity holds nothing"
        );
        assert_eq!(first["refs"]["note.lane"]["node"], id(22));
        assert_eq!(
            first["refs"]["note.lane"]["path"],
            format!("{drums}/lane-2")
        );
        let second = at(&nodes, &format!("{drums}/pattern/note-2"));
        assert_eq!(second["values"]["note.start"], 2 * 240);
        assert_eq!(second["values"]["note.velocity"], 90);
    }

    #[test]
    fn the_old_kinds_and_lengths_go_and_the_format_is_set() {
        let nodes = records(&upgrade(&old()).unwrap());
        assert!(nodes.iter().all(|n| !matches!(kind_of(n), "step" | "beat")));
        let track = at(&nodes, "/arrangements/arrangement/track");
        assert!(track.get("values").is_none(), "its length went");
        assert_eq!(
            at(&nodes, "/arrangements/arrangement")["values"][FORMAT_KEY],
            FORMAT
        );
        let ids: BTreeSet<&str> = nodes.iter().map(|n| n["id"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), nodes.len(), "every id is its own");
    }

    #[test]
    fn the_result_loads_clean_and_is_the_same_every_time() {
        let out = upgrade(&old()).unwrap();
        assert_eq!(out, upgrade(&old()).unwrap(), "nothing is random");
        let registry = Document::<Shard>::new(MemoryStore::default())
            .unwrap()
            .tree()
            .registry()
            .clone();
        let (tree, report) = Tree::load(&out, registry).unwrap();
        assert!(report.issues.is_empty(), "{:?}", report.issues);
        let arr = om::arrangement_node(&tree).unwrap();
        let tracker = om::read_tracker(arr);
        assert_eq!(tracker.tracks[0].length, 8);
        let s = tracker.tracks[0].steps[1];
        assert_eq!((s.on, s.hold, s.velocity, s.nudge), (true, 3, 90, -10));
        assert!(!tracker.tracks[0].steps[3].on);
        assert_eq!(tracker.tracks[0].steps[3].pitch, 5);
        let hits = &tracker.tracks[1].drums.as_ref().unwrap().lanes[1].hits;
        assert_eq!((hits[0], hits[2]), (127, 90));
        assert_eq!(arr.value(om::ARRANGEMENT_FORMAT), Some(V::Int(3)));
    }

    /// A format-2 file: a track of 4 steps, a drums track of 64 and a track
    /// with no pattern.
    #[test]
    fn a_pattern_gets_a_label_and_its_track_a_clip_over_the_longest() {
        let arr = "/arrangements/arrangement";
        let text = file(vec![
            json!({ "path": "/", "id": id(1), "type": "root" }),
            json!({ "path": "/arrangements", "id": id(2), "type": "category" }),
            json!({
                "path": arr, "id": id(3), "type": "arrangement",
                "values": { "arrangement.format": 2 },
                "orders": { "tracks": [id(4), id(20), id(30)] },
            }),
            rec(&format!("{arr}/track"), 4, "track", json!({})),
            rec(
                &format!("{arr}/track/pattern"),
                5,
                "pattern",
                json!({ "pattern.length": 960 }),
            ),
            rec(&format!("{arr}/drums"), 20, "drums", json!({})),
            rec(
                &format!("{arr}/drums/pattern"),
                21,
                "pattern",
                json!({ "pattern.length": 15360 }),
            ),
            rec(&format!("{arr}/track-2"), 30, "track", json!({})),
        ]);
        let out = upgrade(&text).unwrap();
        assert_eq!(out, upgrade(&text).unwrap(), "nothing is random");
        let nodes = records(&out);
        assert_eq!(
            at(&nodes, &format!("{arr}/timeline"))["values"]["timeline.loop-end"],
            4 * BAR_TICKS
        );
        for track in ["track", "drums"] {
            let pattern = at(&nodes, &format!("{arr}/{track}/pattern"));
            assert_eq!(pattern["values"]["pattern.label"], "A");
            let clip = at(&nodes, &format!("{arr}/{track}/clip"));
            assert_eq!(clip["values"]["clip.length"], 4 * BAR_TICKS);
            assert_eq!(clip["refs"]["clip.pattern"]["node"], pattern["id"]);
        }
        assert!(!nodes
            .iter()
            .any(|n| path_of(n) == Some(&format!("{arr}/track-2/clip"))));
        let ids: BTreeSet<&str> = nodes.iter().map(|n| n["id"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), nodes.len(), "every id is its own");
        let registry = Document::<Shard>::new(MemoryStore::default())
            .unwrap()
            .tree()
            .registry()
            .clone();
        let (_, report) = Tree::load(&out, registry).unwrap();
        assert!(report.issues.is_empty(), "{:?}", report.issues);
    }

    #[test]
    fn a_file_already_at_the_current_format_comes_back_unchanged() {
        let out = upgrade(&old()).unwrap();
        assert_eq!(upgrade(&out).unwrap(), out);
    }

    #[test]
    fn a_file_from_a_newer_shard_is_refused() {
        let newer = old().replace(
            "\"arrangement.tempo\":100.0",
            "\"arrangement.tempo\":100.0,\"arrangement.format\":4",
        );
        let e = upgrade(&newer).unwrap_err();
        assert!(e.contains("newer Shard"), "{e}");
    }

    #[test]
    fn what_is_not_a_rhizome_file_is_left_for_rhizome_to_say() {
        for text in ["not json", "{}", r#"{"rhizome":1,"nodes":[]}"#] {
            assert_eq!(upgrade(text).unwrap(), text);
        }
    }
}

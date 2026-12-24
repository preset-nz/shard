//! A sketch: a document described flat, the way a script or a model writes
//! one, made into a `.shard` by the session's own verbs. `just shard-write`
//! runs it for the `pattern-to-shard` skill, so the skill never writes
//! rhizome's tree itself and cannot drift from the object model.
//!
//! ```json
//! {
//!   "tracker": { "tempo": 87, "swing": 0, "tracks": [
//!     { "length": 16, "steps": [ ... ] },
//!     { "length": 32, "gain": 0.7, "drums": { "on": true, "lanes": [ { "hits": [ 110, 0, ... ] } ] } }
//!   ] },
//!   "patch": { "fm.on": 1, "patch.length": 2 },
//!   "effects": [ { "kind": "drive", "amount": 14, "mix": 0.4 } ],
//!   "arrangement": { "arrangement.amp.gain": 0.9 }
//! }
//! ```
//!
//! `tracker` is `Tracker`'s own shape: a track with `drums` is a drums track
//! (epic 28, story d), the rest melody tracks, in order. A track may also
//! list `notes` (epic 63), which are the track's content and win over its
//! `steps` or lanes' `hits`, as `Note` says it: `start` and `length` in ticks
//! (960 to a quarter note, 240 to a sixteenth, counted from 0), `pitch` in
//! semitones from the patch's own pitch, `velocity`, `on`, and on a drums
//! track `lane`, the place of the lane the hit is on. Any left out takes
//! `Note`'s default (a velocity of 127, on, length 0 for the patch's own
//! Hold time). A note held past 16 sixteenths, or between steps, can only
//! be written this way. A drums track's
//! `lanes` are hits by place on the four it is made with: Kick, Snare, Hat
//! closed and Hat open (`tracker::STANDARD_LANES`). The session gets
//! those tracks; a sketch that lists no drums track keeps a new session's,
//! switched off, as the Drums lane was before drums were tracks. `patch` and `arrangement` are rows by
//! id; an id left out keeps its default. `effects` is the patch's chain in
//! order, each with its kind and its rows by name. A track in `tracker`,
//! melody or drums, takes `effects` of its own in the same shape: they run
//! after its patch or kit, and reach that track alone, so two tracks on one
//! patch can sound different. Anything the session refuses fails the write,
//! by name.
//!
//! ```json
//! { "length": 16, "effects": [ { "kind": "delay", "mix": 0.4, "time": 375 } ] }
//! ```
//!
//! A track's own `steps`, `notes` and hits are its pattern "A", played by one
//! clip, the loop region as long as the longest. A whole song adds, on a
//! track, `patterns` (more of them, each shaped as a track is, `label` its
//! name: "B") and `clips` (which pattern plays from which `bar`, counted
//! from 1, for how many `bars`; `"pattern": "A"` is the track's own). A track
//! with `patterns` lists its `clips`, every pattern is played by one, and no
//! two overlap. The loop region then runs from bar 1 to the end of the last
//! clip of any track.
//!
//! ```json
//! { "length": 16, "notes": [],
//!   "patterns": [ { "label": "B", "length": 16, "notes": [] } ],
//!   "clips": [ { "pattern": "A", "bar": 1, "bars": 8 },
//!              { "pattern": "B", "bar": 9, "bars": 4 },
//!              { "pattern": "A", "bar": 13, "bars": 4 } ] }
//! ```
//!
//! Layering across tracks needs more than one patch, so two more lists:
//!
//! ```json
//! {
//!   "patches": [
//!     { "name": "Sub", "rows": { "fm.on": 1 }, "effects": [], "tracks": [0] }
//!   ],
//!   "lanes": [
//!     { "track": 2, "lane": 4, "name": "Boom", "plays": "material", "material": "~/Samples/kick.wav" }
//!   ]
//! }
//! ```
//!
//! Each of `patches` is a patch of its own, named, played by the tracks
//! (by place) it lists. The first is the session's own patch when `patch`
//! and `effects` are empty, else a new one. Each of `lanes` sets what one
//! drums lane plays and its name, adding lanes up to it first, so its hits
//! can sit in `tracker`. A `material` is a WAV's path (`~` is home), added
//! to the pool once. A track's `label` in `tracker` names it.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use shard_dsp::fx;
use shard_dsp::params::PARAMS;

use crate::clips::ClipEdit;
use crate::notes;
use crate::object_model::{BAR_TICKS, TRACK_PREFIX};
use crate::session::Session;
#[cfg(test)]
use crate::tracker::IN_ORDER;
use crate::tracker::{Note, Track, Tracker};
#[cfg(test)]
use shard_dsp::schedule::TICKS_PER_STEP;

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sketch {
    pub tracker: Option<SketchTracker>,
    pub patch: BTreeMap<String, f32>,
    pub effects: Vec<Effect>,
    pub arrangement: BTreeMap<String, f32>,
    pub patches: Vec<PatchSketch>,
    pub lanes: Vec<LaneSketch>,
}

/// `Tracker`, its tracks with their `notes` beside `steps`.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct SketchTracker {
    pub tempo: f32,
    pub swing: f32,
    pub tracks: Vec<SketchTrack>,
}

impl Default for SketchTracker {
    fn default() -> Self {
        let t = Tracker::default();
        Self {
            tempo: t.tempo,
            swing: t.swing,
            tracks: t.tracks.into_iter().map(SketchTrack::from).collect(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SketchTrack {
    #[serde(flatten)]
    pub track: Track,
    /// The track's notes; when there are any they are what it holds.
    #[serde(default)]
    pub notes: Vec<Note>,
    /// Its patterns beyond its own, each named by `label`.
    #[serde(default)]
    pub patterns: Vec<SketchPattern>,
    /// Where its patterns play; none, one clip of its own.
    #[serde(default)]
    pub clips: Vec<SketchClip>,
    /// Its own chain, after its patch or kit.
    #[serde(default)]
    pub effects: Vec<Effect>,
}

/// A further pattern, shaped as a track is.
#[derive(Debug, Deserialize)]
pub struct SketchPattern {
    #[serde(flatten)]
    pub track: Track,
    #[serde(default)]
    pub notes: Vec<Note>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SketchClip {
    pub pattern: String,
    /// Counted from 1.
    pub bar: u32,
    pub bars: u32,
}

/// `track`, its notes, when it has any, made its content.
fn with_notes(track: &Track, own: &[Note], shown_at: f32) -> Track {
    let mut t = track.clone();
    if !own.is_empty() {
        t.notes = own.to_vec();
        notes::sanitise(&mut t.notes);
        notes::sort(&mut t.notes);
        match &mut t.drums {
            Some(kit) => {
                for (place, lane) in kit.lanes.iter_mut().enumerate() {
                    lane.hits = notes::hits_view(&t.notes, 0, place);
                }
            }
            None => t.steps = notes::steps_view(&t.notes, 0, shown_at),
        }
    }
    t
}

impl From<Track> for SketchTrack {
    fn from(track: Track) -> Self {
        Self {
            track,
            notes: Vec::new(),
            patterns: Vec::new(),
            clips: Vec::new(),
            effects: Vec::new(),
        }
    }
}

impl SketchTracker {
    /// The tracker it describes. A track with notes has them as its content
    /// and its steps (or lanes' hits) made to show them, at `shown_at`, the
    /// tempo the session holds now, which is what the write compares by.
    fn tracker(&self, shown_at: f32) -> Tracker {
        let tracks = self
            .tracks
            .iter()
            .map(|s| with_notes(&s.track, &s.notes, shown_at))
            .collect();
        Tracker {
            tempo: self.tempo,
            swing: self.swing,
            tracks,
        }
    }
}

/// One patch of several: a layer, played by the tracks it lists.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PatchSketch {
    pub name: String,
    pub rows: BTreeMap<String, f32>,
    pub effects: Vec<Effect>,
    /// Melody tracks by place in `tracker`.
    pub tracks: Vec<usize>,
}

/// What one drums lane plays.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LaneSketch {
    /// The drums track, by place in `tracker`.
    pub track: usize,
    pub lane: usize,
    pub name: String,
    /// A `lane.kind`: kick, snare, hat or material.
    pub plays: String,
    /// A WAV's path, for a `material` lane.
    pub material: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Effect {
    pub kind: String,
    #[serde(flatten)]
    pub rows: BTreeMap<String, f32>,
}

/// Writes `sketch` into `session`, which should be fresh.
pub fn apply(sketch: &Sketch, session: &Session) -> Result<(), String> {
    if let Some(tracker) = &sketch.tracker {
        let mut want = tracker.tracker(session.tracker().tempo).sanitised();
        if !want.tracks.iter().any(Track::is_drums) {
            want.tracks.push(Track::drums());
        }
        shape(session, &want)?;
        for lane in &sketch.lanes {
            while lane_count(session, lane.track)? <= lane.lane {
                session.add_lane(lane.track)?;
            }
        }
        let labels: Vec<String> = want.tracks.iter().map(|t| t.label.clone()).collect();
        session.set_tracker(want)?;
        for (k, label) in labels.iter().enumerate() {
            if !label.is_empty() {
                session.rename_track(k, label)?;
            }
        }
        arrange(tracker, session)?;
    }
    for lane in &sketch.lanes {
        plays(session, lane)
            .map_err(|e| format!("lane {} of track {}: {e}", lane.lane + 1, lane.track + 1))?;
    }
    rows(session, sketch.patch.iter().chain(&sketch.arrangement))?;
    effects(session, "patch", &sketch.effects)?;
    let mut fresh = sketch.patch.is_empty() && sketch.effects.is_empty();
    for p in &sketch.patches {
        let id = if fresh {
            session.current_patch().ok_or("the session has no patch")?
        } else {
            session.new_patch()?
        };
        fresh = false;
        if !p.name.is_empty() {
            session.rename_patch(id, &p.name)?;
        }
        rows(session, p.rows.iter()).map_err(|e| format!("{}: {e}", p.name))?;
        effects(session, "patch", &p.effects).map_err(|e| format!("{}: {e}", p.name))?;
        for &k in &p.tracks {
            session
                .set_track_patch(k, id)
                .map_err(|e| format!("{}: track {}: {e}", p.name, k + 1))?;
        }
    }
    if let Some(tracker) = &sketch.tracker {
        track_effects(tracker, session)?;
    }
    Ok(())
}

/// Each track's own effects, added to it while it is the selected one, as
/// the window adds them. The selection is put back.
fn track_effects(sketch: &SketchTracker, session: &Session) -> Result<(), String> {
    let was = session.selected_track();
    for (k, t) in sketch.tracks.iter().enumerate() {
        if t.effects.is_empty() {
            continue;
        }
        session
            .select_track(k)
            .and_then(|_| effects(session, "track", &t.effects))
            .map_err(|e| format!("track {}: {e}", k + 1))?;
    }
    if let Some(k) = was {
        session.select_track(k)?;
    }
    Ok(())
}

/// A clip of a song: its pattern's place among the track's (its own first),
/// and its bars, from 0.
struct Placed {
    pattern: usize,
    start: u32,
    length: u32,
}

/// The clips of one track, by start. Refused when one names no pattern, a
/// pattern has none, or two overlap.
fn placed(t: &SketchTrack) -> Result<Vec<Placed>, String> {
    let names: Vec<&str> = std::iter::once("A")
        .chain(t.patterns.iter().map(|p| p.track.label.as_str()))
        .collect();
    if let Some(n) = (1..names.len()).find(|&i| {
        names[i].is_empty() || names[..i].iter().any(|n| n.eq_ignore_ascii_case(names[i]))
    }) {
        return Err(format!(
            "each of patterns needs a label of its own, not \"A\" (the track's own): \"{}\"",
            names[n]
        ));
    }
    let mut out = Vec::new();
    for c in &t.clips {
        let pattern = names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&c.pattern))
            .ok_or_else(|| format!("a clip names pattern \"{}\", which isn't listed", c.pattern))?;
        if c.bar == 0 || c.bars == 0 {
            return Err("a clip's bar counts from 1, and it has a bar at least".into());
        }
        out.push(Placed {
            pattern,
            start: c.bar - 1,
            length: c.bars,
        });
    }
    out.sort_by_key(|p| p.start);
    if out
        .windows(2)
        .any(|w| w[0].start.saturating_add(w[0].length) > w[1].start)
    {
        return Err("two clips overlap".into());
    }
    if let Some(i) = (0..names.len()).find(|&i| !out.iter().any(|c| c.pattern == i)) {
        return Err(format!("no clip plays pattern \"{}\"", names[i]));
    }
    Ok(out)
}

/// The selected clip and its pattern, which the edit just made or picked.
fn selected(session: &Session, track: usize) -> Result<(u64, u64), String> {
    let timeline = session.timeline();
    timeline
        .selected
        .and_then(|id| timeline.tracks[track].clips.iter().find(|c| c.id == id))
        .and_then(|c| Some((c.id, c.pattern?)))
        .ok_or_else(|| "the new clip has no pattern".to_string())
}

/// Lays out every track that lists `clips`: its further patterns written,
/// its clips put where it says, and the loop region over the song. The
/// patterns are made and held past the song's end while the clips are copied
/// into place, so no clip lands on another.
fn arrange(sketch: &SketchTracker, session: &Session) -> Result<(), String> {
    if sketch.tracks.iter().all(|t| t.clips.is_empty()) {
        if sketch.tracks.iter().any(|t| !t.patterns.is_empty()) {
            return Err("a track with patterns lists its clips".into());
        }
        return Ok(());
    }
    let songs: Vec<(usize, &SketchTrack, Vec<Placed>)> = sketch
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.clips.is_empty() || !t.patterns.is_empty())
        .map(|(k, t)| {
            placed(t)
                .map(|p| (k, t, p))
                .map_err(|e| format!("track {}: {e}", k + 1))
        })
        .collect::<Result<_, _>>()?;
    let clips_end = songs
        .iter()
        .flat_map(|(_, _, p)| p.iter().map(|c| c.start.saturating_add(c.length)))
        .max()
        .unwrap_or(1);
    // A track with no clips of its own keeps the one clip it has.
    let others_end = session
        .timeline()
        .tracks
        .iter()
        .enumerate()
        .filter(|(k, _)| !songs.iter().any(|s| s.0 == *k))
        .flat_map(|(_, t)| t.clips.iter())
        .map(|c| (c.start + c.length).div_ceil(BAR_TICKS))
        .max()
        .unwrap_or(1);
    let bars = |n: u32| n.saturating_mul(BAR_TICKS);
    for (k, t, clips) in &songs {
        let k = *k;
        let edit = |e: ClipEdit| {
            session
                .edit_clips(&e)
                .map_err(|why| format!("track {}: {why}", k + 1))
        };
        let own = session.timeline().tracks[k]
            .clips
            .first()
            .map(|c| c.id)
            .ok_or_else(|| format!("track {} has no clip", k + 1))?;
        // Past every clip there is to be, and the ones there are.
        let mut scratch = session.timeline().tracks[k]
            .clips
            .iter()
            .map(|c| (c.start + c.length).div_ceil(BAR_TICKS))
            .max()
            .unwrap_or(1)
            .max(clips_end);
        let own_bars = session.timeline().tracks[k].clips[0]
            .length
            .div_ceil(BAR_TICKS);
        edit(ClipEdit::Move {
            clip: own,
            track: k,
            start: bars(scratch),
        })?;
        let mut sources = vec![selected(session, k)?.0];
        scratch += own_bars;
        for p in &t.patterns {
            let shown_at = session.tracker().tempo;
            let want = with_notes(&p.track, &p.notes, shown_at);
            let length = crate::tracker::snap_length(want.length);
            let held = (length * shard_dsp::schedule::TICKS_PER_STEP).div_ceil(BAR_TICKS);
            edit(ClipEdit::Add {
                track: k,
                start: bars(scratch),
                length: bars(held),
            })?;
            let (clip, pattern) = selected(session, k)?;
            let mut next = session.tracker();
            let to = &mut next.tracks[k];
            to.length = length;
            to.steps = want.steps;
            to.notes = want.notes;
            if let (Some(to), Some(from)) = (&mut to.drums, &want.drums) {
                for (lane, hits) in to.lanes.iter_mut().zip(&from.lanes) {
                    lane.hits.clone_from(&hits.hits);
                }
            }
            session.set_tracker(next)?;
            edit(ClipEdit::Rename {
                pattern,
                label: p.track.label.clone(),
            })?;
            sources.push(clip);
            scratch += held;
        }
        for c in clips {
            edit(ClipEdit::Duplicate {
                clip: sources[c.pattern],
                track: None,
                start: Some(bars(c.start)),
            })?;
            let (made, _) = selected(session, k)?;
            edit(ClipEdit::Resize {
                clip: made,
                start: bars(c.start),
                length: bars(c.length),
            })?;
        }
        for clip in sources {
            edit(ClipEdit::Delete { clip })?;
        }
    }
    session.select_clip(None)?;
    session.edit_clips(&ClipEdit::SetLoop {
        start: 0,
        end: bars(clips_end.max(others_end)),
    })?;
    Ok(())
}

/// Rows by id, into the current patch or the arrangement.
fn rows<'a>(
    session: &Session,
    rows: impl Iterator<Item = (&'a String, &'a f32)>,
) -> Result<(), String> {
    for (id, &v) in rows {
        if fx::parse_row(id).is_some() || fx::is_order_row(id) {
            return Err(format!("{id}: effects go in \"effects\", by kind"));
        }
        session.set_param(id, v).map_err(|e| format!("{id}: {e}"))?;
    }
    Ok(())
}

/// Effects added to a chain, in order: the current patch's (`patch`) or the
/// selected track's (`track`).
fn effects(session: &Session, layer: &str, effects: &[Effect]) -> Result<(), String> {
    let prefix = if layer == "track" { TRACK_PREFIX } else { "" };
    for effect in effects {
        let n = session.fx_add(layer, &effect.kind)?;
        for (row, &v) in &effect.rows {
            let row_id = fx::row_id(n, &format!("{}.{row}", effect.kind));
            // The session lets an effect row it lacks pass, as a knob mapped
            // to a removed effect does; a sketch's is a misspelling.
            if !PARAMS.iter().any(|d| d.id == row_id) {
                return Err(format!("{} has no row \"{row}\"", effect.kind));
            }
            let id = format!("{prefix}{row_id}");
            session
                .set_param(&id, v)
                .map_err(|e| format!("{id}: {e}"))?;
        }
    }
    Ok(())
}

fn lane_count(session: &Session, track: usize) -> Result<usize, String> {
    session
        .tracker()
        .tracks
        .get(track)
        .and_then(|t| t.drums.as_ref())
        .map(|k| k.lanes.len())
        .ok_or_else(|| format!("track {} is no drums track", track + 1))
}

/// Names a lane and sets what it plays, adding its material to the pool.
fn plays(session: &Session, lane: &LaneSketch) -> Result<(), String> {
    let material = match &lane.material {
        Some(path) => {
            let path = match path.strip_prefix("~/") {
                Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
                None => path.clone(),
            };
            let find = || {
                session
                    .pool()
                    .materials
                    .iter()
                    .find(|m| m.path.as_deref() == Some(path.as_str()))
                    .map(|m| m.id)
            };
            if find().is_none() {
                session.add_material(&path)?;
            }
            Some(find().ok_or_else(|| format!("{path} did not join the pool"))?)
        }
        None => None,
    };
    if !lane.plays.is_empty() {
        session.set_lane_plays(lane.track, lane.lane, &lane.plays, material)?;
    }
    if !lane.name.is_empty() {
        session.rename_lane(lane.track, lane.lane, &lane.name)?;
    }
    Ok(())
}

/// Adds and removes tracks until the session's are `want`'s kinds, place by
/// place: `set_tracker` matches tracks by place and never adds one.
fn shape(session: &Session, want: &Tracker) -> Result<(), String> {
    let kinds = |t: &Tracker| t.tracks.iter().map(Track::is_drums).collect::<Vec<_>>();
    let (have, want) = (kinds(&session.tracker()), kinds(want));
    let keep = have.iter().zip(&want).take_while(|(a, b)| a == b).count();
    let remove = || -> Result<(), String> {
        for _ in keep..have.len() {
            session.remove_track(keep)?;
        }
        Ok(())
    };
    let add = || -> Result<(), String> {
        for &drums in &want[keep..] {
            session.add_track(drums)?;
        }
        Ok(())
    };
    // The first melody track stays until another arrives.
    if keep > 0 {
        remove()?;
        add()
    } else {
        add()?;
        remove()
    }
}

/// `just shard-write <sketch.json> <out.shard>`.
#[test]
fn write_a_sketch() {
    let (Ok(input), Ok(output)) = (std::env::var("SHARD_SKETCH"), std::env::var("SHARD_OUT"))
    else {
        return;
    };
    let text = std::fs::read_to_string(&input).expect("the sketch reads");
    let sketch: Sketch = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{input}: {e}"));
    let r = crate::session_tests::rig();
    apply(&sketch, &r.session).unwrap_or_else(|e| panic!("{input}: {e}"));
    r.session.save(Path::new(&output)).expect("the file writes");
    println!("wrote {output}");
}

#[test]
fn a_sketch_writes_its_tracker_values_and_chain() {
    let sketch: Sketch = serde_json::from_str(
        r#"{
            "tracker": { "tempo": 87, "tracks": [
                { "length": 16, "gain": 0.8 },
                { "length": 32, "gain": 0.7, "drums": { "on": true, "tune": -2, "lanes": [ { "hits": [110] } ] } }
            ] },
            "patch": { "fm.on": 1, "filter.cutoff": 420 },
            "effects": [ { "kind": "drive", "amount": 14 }, { "kind": "drive", "mix": 0.5 } ],
            "arrangement": { "arrangement.amp.gain": 0.7 }
        }"#,
    )
    .unwrap();
    let r = crate::session_tests::rig();
    apply(&sketch, &r.session).unwrap();
    assert_eq!(r.session.tracker().tempo, 87.0);
    assert_eq!(r.bank.get_by_id("filter.cutoff"), Some(420.0));
    assert_eq!(r.arrangement.get_by_id("arrangement.amp.gain"), Some(0.7));
    let t = r.session.tracker();
    assert_eq!(t.tracks[0].gain, 0.8);
    let (hits, sound, gain) = t.kit(0, &IN_ORDER).expect("the drums track");
    let on_lane_0 = |tick| hits.events.iter().find(|e| e.lane == 0 && e.tick == tick);
    assert_eq!(
        (
            t.tracks[1].length,
            on_lane_0(0).map(|e| e.velocity),
            on_lane_0(TICKS_PER_STEP).is_some()
        ),
        (32, Some(110), false)
    );
    assert_eq!((sound.on, sound.tune, gain), (true, -2.0, 0.7));
    let order = fx::order_of(&r.bank);
    assert_eq!(order.len(), 2, "two drives, in order");
    let (first, second) = (order.as_slice()[0] as usize, order.as_slice()[1] as usize);
    assert_eq!(
        r.bank.get_by_id(&fx::row_id(first, "drive.amount")),
        Some(14.0)
    );
    assert_eq!(
        r.bank.get_by_id(&fx::row_id(second, "drive.mix")),
        Some(0.5)
    );
}

#[test]
fn a_sketch_with_a_row_that_does_not_exist_fails_by_name() {
    let r = crate::session_tests::rig();
    let bad: Sketch = serde_json::from_str(r#"{ "patch": { "fm.nonsense": 1 } }"#).unwrap();
    let e = apply(&bad, &r.session).unwrap_err();
    assert!(e.contains("fm.nonsense"), "{e}");
    let raw: Sketch = serde_json::from_str(r#"{ "patch": { "fx.0.drive.amount": 1 } }"#).unwrap();
    assert!(apply(&raw, &r.session).unwrap_err().contains("effects"));
    let unknown_kind: Sketch =
        serde_json::from_str(r#"{ "effects": [ { "kind": "wobble" } ] }"#).unwrap();
    assert!(apply(&unknown_kind, &r.session).is_err());
}

#[test]
fn a_sketch_gets_the_tracks_it_lists() {
    // No drums track: a new session's stays, switched off. Two melody tracks
    // and a drums track: one melody track added between, in order.
    let r = crate::session_tests::rig();
    let melody: Sketch = serde_json::from_str(
        r#"{ "tracker": { "tracks": [ { "length": 8 }, { "length": 4 } ] } }"#,
    )
    .unwrap();
    apply(&melody, &r.session).unwrap();
    let t = r.session.tracker();
    assert_eq!(
        t.slots(),
        vec![
            crate::tracker::Slot::Melody(0),
            crate::tracker::Slot::Melody(1),
            crate::tracker::Slot::Drums(0)
        ]
    );
    assert!(!t.kit(0, &IN_ORDER).unwrap().1.on);

    let r = crate::session_tests::rig();
    let mixed: Sketch = serde_json::from_str(
        r#"{ "tracker": { "tracks": [ { "length": 8 }, { "length": 4 }, { "drums": { "on": true } } ] } }"#,
    )
    .unwrap();
    apply(&mixed, &r.session).unwrap();
    let t = r.session.tracker();
    assert_eq!(
        t.slots(),
        vec![
            crate::tracker::Slot::Melody(0),
            crate::tracker::Slot::Melody(1),
            crate::tracker::Slot::Drums(0)
        ]
    );
    assert_eq!((t.tracks[0].length, t.tracks[1].length), (8, 4));
    assert!(t.kit(0, &IN_ORDER).unwrap().1.on);
}

#[test]
fn a_sketch_writes_one_patch_a_layer_and_names_its_lanes() {
    // Three melody tracks, each playing a patch of its own (the first the
    // session's own), and a kit with a fifth lane added and named.
    let sketch: Sketch = serde_json::from_str(
        r#"{
            "tracker": { "tracks": [
                { "label": "Sub", "length": 16 },
                { "label": "Body", "length": 16 },
                { "length": 16 },
                { "drums": { "on": true, "lanes": [ {}, {}, {}, {}, { "hits": [100] } ] } }
            ] },
            "patches": [
                { "name": "Sub", "rows": { "fm.on": 1, "fm.freq": 55 }, "tracks": [0] },
                { "name": "Body", "rows": { "fm.on": 1, "fm.freq": 110 },
                  "effects": [ { "kind": "reverb", "mix": 0.4 } ], "tracks": [1, 2] }
            ],
            "lanes": [ { "track": 3, "lane": 4, "name": "Thud", "plays": "kick" } ]
        }"#,
    )
    .unwrap();
    let r = crate::session_tests::rig();
    apply(&sketch, &r.session).unwrap();
    let t = r.session.tracker();
    assert_eq!(
        t.tracks
            .iter()
            .map(|t| t.label.as_str())
            .collect::<Vec<_>>(),
        ["Sub", "Body", "", ""]
    );
    let patches = r.session.patches();
    assert_eq!(patches.len(), 2, "one patch a layer, none spare");
    let (sub, body) = (patches[0].id, patches[1].id);
    assert_eq!(
        (t.tracks[0].patch, t.tracks[1].patch, t.tracks[2].patch),
        (Some(sub), Some(body), Some(body))
    );
    r.session.select_patch(sub).unwrap();
    assert_eq!(r.bank.get_by_id("fm.freq"), Some(55.0));
    r.session.select_patch(body).unwrap();
    assert_eq!(r.bank.get_by_id("fm.freq"), Some(110.0));
    assert_eq!(fx::order_of(&r.bank).len(), 1, "the reverb is Body's alone");
    let kit = t.tracks[3].drums.as_ref().unwrap();
    assert_eq!(kit.lanes.len(), 5);
    assert_eq!(
        (kit.lanes[4].label.as_str(), kit.lanes[4].kind.as_str()),
        ("Thud", "kick")
    );
    assert_eq!(kit.lanes[4].hits[0], 100);
}

#[test]
fn a_sketch_writes_a_tracks_notes_beside_steps() {
    // A bass note held 22 sixteenths, one between steps, a hit between steps
    // on a drums lane; the steps and hits show them as the strip would.
    let sketch: Sketch = serde_json::from_str(
        r#"{ "tracker": { "tempo": 100, "tracks": [
            { "length": 32, "notes": [
                { "start": 0, "length": 5280, "pitch": -5, "velocity": 100 },
                { "start": 5400, "length": 600, "pitch": 3 }
            ] },
            { "length": 16, "drums": { "on": true }, "notes": [
                { "start": 0, "velocity": 110, "lane": 0 },
                { "start": 840, "velocity": 80, "lane": 1 }
            ] }
        ] } }"#,
    )
    .unwrap();
    let r = crate::session_tests::rig();
    apply(&sketch, &r.session).unwrap();
    let t = r.session.tracker();
    let held: Vec<_> = t.tracks[0]
        .notes
        .iter()
        .map(|n| (n.start, n.length, n.pitch))
        .collect();
    assert_eq!(held, vec![(0, 5280, -5), (5400, 600, 3)]);
    assert_eq!(t.tracks[0].steps[0].hold, 16, "the strip shows what it can");
    assert_eq!(t.tracks[0].steps[0].pitch, -5);
    let hits: Vec<_> = t.tracks[1]
        .notes
        .iter()
        .map(|n| (n.start, n.lane, n.velocity))
        .collect();
    assert_eq!(hits, vec![(0, Some(0), 110), (840, Some(1), 80)]);
    let kit = t.tracks[1].drums.as_ref().unwrap();
    assert_eq!(kit.lanes[0].hits[0], 110);
    // Written to a file and opened again: the same notes.
    let dir = std::env::temp_dir().join(format!("shard-sketch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("notes.shard");
    r.session.save(&out).unwrap();
    let again = crate::session_tests::rig();
    again.session.open(&out).unwrap();
    assert_eq!(again.session.tracker().tracks[0].notes, t.tracks[0].notes);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_sketch_writes_a_song_of_patterns_and_clips() {
    let sketch: Sketch = serde_json::from_str(
        r#"{ "tracker": { "tempo": 100, "tracks": [
            { "length": 16, "notes": [ { "start": 0, "pitch": 0 } ],
              "patterns": [ { "label": "Turn", "length": 16, "notes": [ { "start": 960, "pitch": 3 } ] } ],
              "clips": [ { "pattern": "A", "bar": 1, "bars": 4 },
                         { "pattern": "A", "bar": 5, "bars": 4 },
                         { "pattern": "Turn", "bar": 9, "bars": 4 },
                         { "pattern": "A", "bar": 13, "bars": 4 } ] },
            { "length": 16, "drums": { "on": true, "lanes": [ { "hits": [110] } ] },
              "clips": [ { "pattern": "A", "bar": 1, "bars": 16 } ] }
        ] } }"#,
    )
    .unwrap();
    let r = crate::session_tests::rig();
    apply(&sketch, &r.session).unwrap();
    let read = |s: &Session| {
        let t = s.tracker();
        let tl = s.timeline();
        assert_eq!((tl.loop_start, tl.loop_end), (0, 16 * BAR_TICKS));
        t.tracks
            .iter()
            .map(|t| {
                let song = t.song.as_ref().expect("a song");
                let mut patterns: Vec<(String, Vec<u32>)> = song
                    .patterns
                    .iter()
                    .map(|p| (p.label.clone(), p.notes.iter().map(|n| n.start).collect()))
                    .collect();
                patterns.sort();
                let clips: Vec<(String, u32, u32)> = song
                    .clips
                    .iter()
                    .map(|c| {
                        (
                            song.patterns[c.pattern].label.clone(),
                            c.start / BAR_TICKS + 1,
                            c.length / BAR_TICKS,
                        )
                    })
                    .collect();
                (patterns, clips)
            })
            .collect::<Vec<_>>()
    };
    let got = read(&r.session);
    assert_eq!(
        got[0].0,
        [("A".to_string(), vec![0]), ("Turn".to_string(), vec![960])]
    );
    let clip = |p: &str, bar, bars| (p.to_string(), bar, bars);
    assert_eq!(
        got[0].1,
        [
            clip("A", 1, 4),
            clip("A", 5, 4),
            clip("Turn", 9, 4),
            clip("A", 13, 4)
        ]
    );
    assert_eq!(got[1].1, [clip("A", 1, 16)]);
    // Written to a file and opened again: the same song.
    let dir = std::env::temp_dir().join(format!("shard-song-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("song.shard");
    r.session.save(&out).unwrap();
    let again = crate::session_tests::rig();
    again.session.open(&out).unwrap();
    assert_eq!(read(&again.session), got);
    std::fs::remove_dir_all(&dir).ok();

    // A pattern no clip plays, and two clips at once, are refused by name.
    for (clips, why) in [
        (r#"[ { "pattern": "A", "bar": 1, "bars": 1 } ]"#, "no clip"),
        (
            r#"[ { "pattern": "A", "bar": 1, "bars": 2 }, { "pattern": "B", "bar": 2, "bars": 1 } ]"#,
            "overlap",
        ),
    ] {
        let bad: Sketch = serde_json::from_str(&format!(
            r#"{{ "tracker": {{ "tracks": [ {{ "length": 16, "patterns": [ {{ "label": "B", "length": 16 }} ], "clips": {clips} }} ] }} }}"#
        ))
        .unwrap();
        let e = apply(&bad, &crate::session_tests::rig().session).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn a_sketch_writes_each_tracks_own_effects() {
    // Two tracks on one patch with different effects, and a reverb on the
    // drums; the written file opens with the same.
    let sketch: Sketch = serde_json::from_str(
        r#"{
            "tracker": { "tracks": [
                { "length": 16, "effects": [ { "kind": "delay", "mix": 0.4, "time": 375 } ] },
                { "length": 16, "effects": [ { "kind": "drive", "mix": 0.5 }, { "kind": "flanger", "mix": 0.3 } ] },
                { "length": 16, "drums": { "on": true }, "effects": [ { "kind": "reverb", "mix": 0.25, "type": 2 } ] }
            ] },
            "patches": [ { "name": "Drone", "rows": { "fm.on": 1 }, "tracks": [0, 1] } ]
        }"#,
    )
    .unwrap();
    // Each track's effect rows that are not at their defaults.
    let read = |r: &crate::session_tests::Rig| {
        r.session
            .plan()
            .track_values
            .iter()
            .map(|values| {
                PARAMS
                    .iter()
                    .zip(values)
                    .filter(|(d, v)| {
                        fx::parse_row(d.id).is_some_and(|(_, row)| !row.ends_with(".on"))
                            && **v != d.default
                    })
                    .map(|(d, v)| (d.id, *v))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let r = crate::session_tests::rig();
    apply(&sketch, &r.session).unwrap();
    assert_eq!(r.session.patches().len(), 1, "one patch, on two tracks");
    let got = read(&r);
    let ids = |k: usize| got[k].iter().map(|(id, _)| *id).collect::<Vec<_>>();
    assert_eq!(ids(0), ["fx.7.delay.mix", "fx.7.delay.time"]);
    assert_eq!(ids(1).len(), 2, "a drive and a flanger: {:?}", ids(1));
    assert_eq!(ids(2).len(), 2, "the reverb and its type: {:?}", ids(2));
    let dir = std::env::temp_dir().join(format!("shard-track-fx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("tracks.shard");
    r.session.save(&out).unwrap();
    let again = crate::session_tests::rig();
    let report = again.session.open(&out).unwrap();
    assert!(report.unknown.is_empty(), "unknown: {:?}", report.unknown);
    assert!(report.refused.is_empty(), "refused: {:?}", report.refused);
    assert_eq!(read(&again), got);
    assert_eq!(
        again.session.plan().track_values,
        r.session.plan().track_values
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_sketch_with_a_track_effect_that_does_not_exist_fails_by_name() {
    for (effect, why) in [
        (r#"{ "kind": "wobble" }"#, "wobble"),
        (r#"{ "kind": "reverb", "nonsense": 1 }"#, "nonsense"),
    ] {
        let bad: Sketch = serde_json::from_str(&format!(
            r#"{{ "tracker": {{ "tracks": [ {{ "length": 16 }}, {{ "length": 16, "effects": [ {effect} ] }} ] }} }}"#
        ))
        .unwrap();
        let e = apply(&bad, &crate::session_tests::rig().session).unwrap_err();
        assert!(e.starts_with("track 2: ") && e.contains(why), "{e}");
    }
}

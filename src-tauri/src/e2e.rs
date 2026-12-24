//! End to end: a `.shard` document in, audio out, through the paths the app
//! takes on open and on play, with no window and no sound card.
//!
//! The document is `tests/fixtures/trip-hop-acid.shard`, in rhizome's format
//! since epic 32 (Georg, 2026-10-04:
//! *"a trip hop drum loop with an acidic bass"*): pattern 6b of
//! `design/drum-programming.md` on its drums track at 82 bpm and 56 % swing,
//! under a two-bar FM line in F through drive and a resonant low-pass that a
//! mod envelope plucks on every note. It opens in the app as it is.
//!
//! The assertions are contracts, not a golden buffer: it loads clean, it
//! stays in range, the drums land where the grid says, and the filter opens
//! and closes on each note. `just e2e` also writes the render to
//! `~/rhizomatic-preset/renders/` to listen to.

use std::path::Path;

use shard_dsp::kit::{KitParams, KitPattern, Lane, LaneKind, MAX_LANES as DRUMS};
use shard_dsp::steps::STEPS;
use shard_dsp::{Engine, Schedule, StepParams};

use crate::session_tests::{rig, Rig};
use crate::tracker::{lane_kind, IN_ORDER};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/trip-hop-acid.shard"
);

/// What the first drums track's kit plays: its grid, its sound, its fader.
type Drums = (KitPattern, KitParams, f32);

/// The document, opened the way File > Open opens it: the first melody
/// track's steps and the first drums track's kit, as the engine plays them.
struct Loaded {
    rig: Rig,
    steps: StepParams,
    drums: Drums,
    /// What the engine is handed: the notes of the first melody track and of
    /// the first drums track, built as the session builds them.
    voice: Schedule,
    kit: Schedule,
    /// What its lanes play, in their order and so in slots from 0.
    lanes: Vec<LaneKind>,
}

/// The same drums with every hit taken out: the track heard without them.
fn silent((mut grid, params, gain): Drums) -> Drums {
    grid.hits = [[0; STEPS]; DRUMS];
    (grid, params, gain)
}

fn open(path: &str) -> (Loaded, crate::session::LoadReport) {
    let rig = rig();
    let report = rig.session.open(Path::new(path)).expect("the file opens");
    // The first melody track's patch made current, so the bank and the
    // modulation rendered are what that track plays, not the first patch.
    let first = rig
        .session
        .tracker()
        .slots()
        .iter()
        .position(|s| matches!(s, crate::tracker::Slot::Melody(_)));
    if let Some(place) = first {
        rig.session.select_track(place).expect("the track selects");
    }
    // What the first melody track's voice plays, its steps on the
    // transport, and the first drums track's kit; none, a silent one.
    let plan = rig.session.plan();
    // The engine plays notes. The measurements below are in steps, so the
    // steps and grids are read back as the notes' view of them.
    let steps = crate::tracker::oracle::params(&plan.tracker, 0);
    let drums = plan.tracker.drums().next().map_or(
        (KitPattern::default(), KitParams::default(), 0.0),
        |t| {
            let (_, sound, gain) = plan.tracker.kit(0, &IN_ORDER).expect("a kit");
            (
                crate::tracker::oracle::kit_pattern(t, &IN_ORDER),
                sound,
                gain,
            )
        },
    );
    let lanes = plan
        .tracker
        .drums()
        .next()
        .and_then(|t| t.drums.as_ref())
        .map(|kit| {
            kit.lanes
                .iter()
                .filter_map(|l| lane_kind(&l.kind))
                .collect()
        })
        .unwrap_or_default();
    (
        Loaded {
            rig,
            steps,
            drums,
            voice: plan.tracker.voice(0),
            kit: plan
                .tracker
                .kit(0, &IN_ORDER)
                .map_or_else(|| Schedule::with_capacity(0), |(s, _, _)| s),
            lanes,
        },
        report,
    )
}

fn load() -> Loaded {
    let (l, report) = open(FIXTURE);
    assert!(report.unknown.is_empty(), "unknown: {:?}", report.unknown);
    assert!(report.refused.is_empty(), "refused: {:?}", report.refused);
    assert!(!report.sample_missing, "a material is missing");
    // The fixture's notes are on the grid: they play what its steps gave.
    crate::tracker::oracle::assert_notes_play_as_steps_did(&l.rig.session.plan().tracker);
    l
}

/// Interleaved stereo, `bars` bars, as the audio callback renders it.
fn render(l: &Loaded, steps: StepParams, drums: Drums, bars: usize) -> Vec<f32> {
    let plan = l.rig.session.plan();
    let (set, refused) = plan.mod_set();
    assert!(refused.is_empty(), "modulation refused: {refused:?}");
    let mut e = Engine::new(SR, 256);
    e.set_region(plan.region);
    e.set_modulation(set);
    // The global LFOs too, or a link to one would sit at the hand's value.
    e.set_globals(plan.global_set().0);
    for (v, kind) in l.lanes.iter().enumerate() {
        e.swap_kit_lane(0, v, Some(Lane::new(*kind, SR)));
    }
    e.set_playing(true);
    let frames = (bars as f32 * step_len(&steps) * 16.0) as usize;
    let mut out = vec![0.0; BLOCK * 2];
    let mut all = Vec::with_capacity(frames * 2 + BLOCK * 2);
    // The notes, handed once as the session hands them. A kit with its hits
    // taken out (`silent`) is handed no notes.
    e.set_voice_schedule(0, l.voice.clone());
    let kit = if drums.0 == l.drums.0 {
        l.kit.clone()
    } else {
        Schedule::from_kit(&drums.0)
    };
    e.set_kit_schedule(0, kit);
    while all.len() < frames * 2 {
        e.set_transport(&steps);
        e.set_voice_on(0, steps.on);
        e.set_kit_params(0, drums.1);
        e.set_kit_gain(0, drums.2);
        e.set_arrangement(&l.rig.arrangement, false);
        e.process_block(&mut out, &l.rig.bank);
        all.extend_from_slice(&out);
    }
    all
}

fn step_len(p: &StepParams) -> f32 {
    SR * 60.0 / p.tempo_bpm / 4.0
}

/// Where step `k` of a loop starts, in frames, with swing.
fn onset(p: &StepParams, k: usize) -> usize {
    let late = if k % 2 == 1 { p.swing } else { 0.0 };
    ((k as f32 + late) * step_len(p)) as usize
}

/// Mean square of the left channel over `frames`.
fn energy(x: &[f32], frames: std::ops::Range<usize>) -> f32 {
    let n = frames.len() as f32;
    frames.map(|i| x[i * 2] * x[i * 2]).sum::<f32>() / n
}

/// Mean square of the left channel's first difference: how much it jumps.
fn edges(x: &[f32], frames: std::ops::Range<usize>) -> f32 {
    let n = frames.len() as f32;
    frames
        .map(|i| (x[i * 2] - x[i * 2 - 2]).powi(2))
        .sum::<f32>()
        / n
}

/// How bright the left channel is over `frames`: the energy of its first
/// difference against its own, so a note getting quieter is not mistaken for
/// one getting darker.
fn brightness(x: &[f32], frames: std::ops::Range<usize>) -> f32 {
    let edges: f32 = frames
        .clone()
        .map(|i| (x[i * 2] - x[i * 2 - 2]).powi(2))
        .sum();
    let level: f32 = frames.map(|i| x[i * 2] * x[i * 2]).sum();
    edges / level.max(1e-12)
}

#[test]
fn the_trip_hop_document_plays_in_range_and_never_drops_out() {
    let l = load();
    let out = render(&l, l.steps, l.drums, 4);
    assert!(out.iter().all(|s| s.is_finite()));
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        (0.2..=0.951).contains(&peak),
        "peak {peak}: the limiter holds it under its ceiling"
    );
    // Hats on every eighth and a bass line between them: no eighth is silent.
    let eighth = (step_len(&l.steps) * 2.0) as usize;
    for (n, start) in (0..out.len() / 2 - eighth).step_by(eighth).enumerate() {
        let e = energy(&out, start..start + eighth);
        assert!(e > 1e-5, "eighth {n} is silent ({e})");
    }
}

#[test]
fn the_trip_hop_drums_are_its_first_drums_track() {
    // Story d moved the kit off the arrangement: the fixture's drums open
    // as a drums track after the bass, on kit 0, switched on, at unity.
    let l = load();
    use crate::tracker::Slot;
    assert_eq!(l.rig.session.slots(), vec![Slot::Melody(0), Slot::Drums(0)]);
    let feed = &l.rig.voices.kits[0];
    assert!(feed.active.load(std::sync::atomic::Ordering::Relaxed));
    let (grid, sound) = l.rig.kit_grid(0);
    assert_eq!((grid, sound, feed.gain()), l.drums);
    assert!(sound.on && grid.length == 32);
}

#[test]
// `k` indexes every voice's row and the step grid, not one slice.
#[allow(clippy::needless_range_loop)]
fn the_drums_land_on_their_steps() {
    // The kit alone, against the same document with the kit muted: what
    // the kit adds starts on the swung grid, not before it.
    let l = load();
    let with = render(&l, l.steps, l.drums, 2);
    let without = render(&l, l.steps, silent(l.drums), 2);
    let added: Vec<f32> = with.iter().zip(&without).map(|(a, b)| a - b).collect();
    let latency = Engine::new(SR, 1).latency();
    let window = (0.015 * SR) as usize;
    let kit = &l.drums.0;
    let mut checked = 0;
    for k in 0..kit.length as usize {
        // Accents only: a ghost under a kick's tail is felt, not measured.
        let loudest = (0..DRUMS).map(|v| kit.hits[v][k]).max().unwrap_or(0);
        if loudest < 80 {
            continue;
        }
        let at = onset(&l.steps, k) + latency;
        // The loop's first step has nothing before it to compare with; the
        // second bar's first step stands in for it.
        if at < window {
            continue;
        }
        // Edges, not level: a hat right after a kick is quieter than the
        // kick's tail, but the tail is smooth and the hat is not.
        let before = edges(&added, at - window..at);
        let after = edges(&added, at..at + window);
        assert!(
            after > before * 2.0 && after > 1e-6,
            "step {k}: {after} after the onset against {before} before it"
        );
        checked += 1;
    }
    assert!(checked >= 10, "only {checked} accents checked");
}

#[test]
fn the_bass_is_acid_its_filter_plucked_on_every_note() {
    // The bass alone. The mod envelope opens the resonant low-pass at each
    // note's start and lets it fall, so a long note is brighter at its start
    // than a step later. The drive brightens a note's loud start a little on
    // its own, so the same render with the link removed is the yardstick.
    let l = load();
    let bass = l.steps;
    let still = load();
    still.rig.session.unlink_param("filter.cutoff").unwrap();
    let plucked = render(&l, bass, silent(l.drums), 2);
    let unplucked = render(&still, bass, silent(l.drums), 2);
    let latency = Engine::new(SR, 1).latency();
    let ms = |t: f32| (t * 0.001 * SR) as usize;
    // The curve spans the note, so the late window is a share of the note's
    // length (two steps held), after the pluck has fallen to rest at 0.69 of it.
    let gate = 2.0 * step_len(&bass);
    let share = |f: f32| (f * gate) as usize;
    let fall = |out: &[f32], at: usize| {
        brightness(out, at + ms(5.0)..at + ms(45.0))
            / brightness(out, at + share(0.75)..at + share(0.95))
    };
    // The two-step notes, on the root and on the fifth.
    for k in [0usize, 10, 16, 26] {
        let at = onset(&bass, k) + latency;
        let (with, without) = (fall(&plucked, at), fall(&unplucked, at));
        assert!(
            with > without * 1.5,
            "step {k}: darkens {with}x plucked against {without}x without; the filter does not move"
        );
    }
}

#[test]
fn render_to_listen() {
    // Only when asked: `just e2e` sets the folder.
    let Ok(dir) = std::env::var("SHARD_RENDERS") else {
        return;
    };
    let l = load();
    let out = render(&l, l.steps, l.drums, 8);
    let path = std::path::Path::new(&dir).join("trip-hop-acid.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).expect("the renders folder is writable");
    for s in out {
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
    println!("wrote {}", path.display());
}

#[test]
fn the_drums_are_heard_over_the_bass() {
    // Georg, 2026-10-04, on the first render: "the wav doesn't have drums,
    // just a squeaky bassline". The kit was in it, 12 dB under a bass that
    // held the limiter down. What the drums add to the limited mix has to be
    // a good part of the bass's own level, or nobody hears them.
    let l = load();
    let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
    let mix = render(&l, l.steps, l.drums, 2);
    let alone = render(&l, l.steps, silent(l.drums), 2);
    let added: Vec<f32> = mix.iter().zip(&alone).map(|(x, y)| x - y).collect();
    let ratio = rms(&added) / rms(&alone);
    assert!(
        ratio > 0.7,
        "the drums add {ratio:.2} of the bass's level to the mix"
    );
}

/// Whether any track has effects of its own.
fn has_track_effects(l: &Loaded) -> bool {
    l.rig.session.read(|d| {
        crate::object_model::tracks(d.tree())
            .iter()
            .any(|t| !t.order(crate::object_model::CHAIN).is_empty())
    })
}

/// The file's whole loop as the app plays it, through `Offline`: every track,
/// each through its own effects. A session feeds one engine, so the file is
/// opened for this one render.
fn as_played(path: &str, drums: bool) -> Vec<f32> {
    let (l, _) = open(path);
    let session = &l.rig.session;
    if !drums {
        let mut tracker = session.tracker();
        for kit in tracker.tracks.iter_mut().filter_map(|t| t.drums.as_mut()) {
            kit.on = false;
        }
        session.set_tracker(tracker).expect("the drums switch off");
    }
    let steps = session.plan().region.map_or(64, |(from, to)| to - from);
    let seconds = steps as f32 * 15.0 / l.steps.tempo_bpm;
    l.rig.render(SR, seconds)
}

/// What `check_a_shard_file` measures and writes. A file with effects on a
/// track is played whole, as the app plays it, and `bars` says nothing. Any
/// other keeps the older render, `bars` of the first melody track and the
/// first drums track, so renders pinned from it stay as they were.
fn checked(path: &str, l: &Loaded, bars: usize, drums: bool) -> Vec<f32> {
    if has_track_effects(l) {
        as_played(path, drums)
    } else if drums {
        render(l, l.steps, l.drums, bars)
    } else {
        render(l, l.steps, silent(l.drums), bars)
    }
}

#[test]
fn a_files_track_effects_are_heard_in_the_check_render() {
    // A reverb on the second of two tracks, on and switched off: the check
    // renders every track, so the two files differ.
    let dir = std::env::temp_dir().join(format!("shard-check-fx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let heard = |on: u8| {
        let sketch: crate::sketch::Sketch = serde_json::from_str(&format!(
            r#"{{ "tracker": {{ "tracks": [
                {{ "length": 16, "gain": 0 }},
                {{ "length": 16, "notes": [ {{ "start": 0, "length": 480 }} ],
                  "effects": [ {{ "kind": "reverb", "mix": 0.8, "on": {on} }} ] }}
            ] }},
            "patches": [ {{ "rows": {{ "patch.length": 2 }}, "tracks": [0, 1] }} ] }}"#
        ))
        .unwrap();
        let r = rig();
        crate::sketch::apply(&sketch, &r.session).unwrap();
        let out = dir.join(format!("{on}.shard"));
        r.session.save(&out).unwrap();
        let path = out.to_str().unwrap();
        let (l, _) = open(path);
        checked(path, &l, 4, true)
    };
    let (wet, dry) = (heard(1), heard(0));
    std::fs::remove_dir_all(&dir).ok();
    // The note is over after half a second; a second later only the reverb
    // is left of it.
    let later = (1.5 * SR) as usize..(1.9 * SR) as usize;
    let (wet, dry) = (energy(&wet, later.clone()), energy(&dry, later));
    assert!(wet > 1e-6 && wet > dry * 10.0, "tail {wet} against {dry}");
}

#[test]
fn check_a_shard_file() {
    // `just shard-check <file>`: any document, measured the way the
    // references in `evals/agent/references/` were tuned. Whether it loads
    // clean, how loud it is, and how the drums sit against the track; then
    // eight bars rendered to listen to.
    let Ok(path) = std::env::var("SHARD_FILE") else {
        return;
    };
    let (l, report) = open(&path);
    println!(
        "loads: {} nodes, {} unknown, {} refused, material missing: {}",
        report.applied,
        report.unknown.len(),
        report.refused.len(),
        report.sample_missing
    );
    let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
    let db = |x: f32| 20.0 * x.max(1e-9).log10();
    if has_track_effects(&l) {
        println!("has track effects: every track is rendered, the whole loop");
    }
    let mix = checked(&path, &l, 4, true);
    let alone = checked(&path, &l, 4, false);
    let added: Vec<f32> = mix.iter().zip(&alone).map(|(x, y)| x - y).collect();
    let peak = mix.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    println!(
        "level: mix {:.1} dBFS RMS, peak {peak:.2}; track alone {:.1} dBFS; drums add {:.2} of the track",
        db(rms(&mix)),
        db(rms(&alone)),
        rms(&added) / rms(&alone).max(1e-9)
    );
    let Ok(dir) = std::env::var("SHARD_RENDERS") else {
        return;
    };
    let stem = std::path::Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("shard");
    let dest = std::path::Path::new(&dir).join(format!("{stem}.wav"));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&dest, spec).expect("the renders folder is writable");
    for s in checked(&path, &l, 8, true) {
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
    println!("wrote {}", dest.display());
}

/// A write to a section the opened file lacks makes it (Georg, 2026-10-14:
/// "writing into a file needs to create the nodes it needs"). The fixture
/// has no ladder and no noise: their rows set, save and come back after a
/// reopen, and the first write's one undo step takes the node away again.
#[test]
fn a_write_to_a_section_the_opened_file_lacks_makes_it() {
    let l = load();
    let s = &l.rig.session;
    let has = |kind: &str| {
        s.read(|d| {
            crate::object_model::patch_node(d.tree(), None)
                .and_then(|p| p.child(kind))
                .is_some()
        })
    };
    assert!(!has("ladder") && !has("noise"), "the fixture lacks both");

    s.set_param("noise.color", -0.5).expect("noise.color");
    assert!(has("noise"), "the write made the noise");
    assert_eq!(s.history().0.as_deref(), Some("Set Colour"));
    s.undo().unwrap();
    assert!(!has("noise"), "one undo step takes both away");
    assert_eq!(l.rig.bank.get_by_id("noise.color"), Some(0.0));

    let rows = [
        ("filter.slope", 1.0),
        ("filter.tracking", 2.0),
        ("ladder.on", 1.0),
        ("ladder.cutoff", 640.0),
        ("ladder.tracking", 1.0),
        ("noise.on", 1.0),
        ("noise.gain", 0.5),
        ("noise.color", -0.5),
        ("dust.on", 1.0),
        ("dust.density", 120.0),
        ("dust.tone", 0.8),
        ("dust.decay", 4.0),
        ("dust.spread", 0.25),
    ];
    for (id, v) in rows {
        s.set_param(id, v).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    s.set_param("arrangement.filter.slope", 1.0)
        .expect("the arrangement's slope");
    let dir = std::env::temp_dir().join(format!("shard-opened-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("opened.shard");
    s.save(&path).expect("it saves");
    let (again, report) = open(path.to_str().unwrap());
    assert!(report.unknown.is_empty(), "unknown: {:?}", report.unknown);
    for (id, v) in rows {
        assert_eq!(again.rig.bank.get_by_id(id), Some(v), "{id}");
    }
    assert_eq!(
        again.rig.arrangement.get_by_id("arrangement.filter.slope"),
        Some(1.0)
    );
}

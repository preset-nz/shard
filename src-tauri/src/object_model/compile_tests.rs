//! The projection's contracts: a session compiles to what the engine reads
//! today, by the code paths that make it today.

use rhizome_core::{NodeId, Tree, Value};
use rhizome_pom::{Document, MemoryStore};
use shard_dsp::arrangement;
use shard_dsp::fx::{self, Kind as Fx};
use shard_dsp::params::{index_of, PARAMS};
use shard_dsp::steps::{HOLD_MAX, STEPS, VELOCITY_MAX};
use shard_dsp::ParamBank;

use super::*;
use crate::materials::Pool;
use crate::tracker::{Kit, Step, Track, Tracker};

fn new_session() -> Document<Shard> {
    Document::new(MemoryStore::default()).expect("Shard's model builds and seeds")
}

fn id(doc: &Document<Shard>, path: &str) -> NodeId {
    doc.tree()
        .at(path)
        .unwrap_or_else(|| panic!("no {path}"))
        .id()
}

/// The first patch's section `kind`, made in an edit of its own: a new
/// patch holds only its material.
fn section(doc: &mut Document<Shard>, kind: &str) -> NodeId {
    let patch = id(doc, "/patches/patch");
    doc.edit("Section", |tx| tx.section(patch, kind)).unwrap().0
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

fn bank_bits(bank: &ParamBank) -> Vec<u32> {
    (0..bank.defs().len())
        .map(|i| bank.get(i).to_bits())
        .collect()
}

#[test]
fn a_new_session_compiles_to_todays_banks_bit_for_bit() {
    let doc = new_session();
    let plan = doc.projection();
    assert_eq!(bits(&plan.patch), bank_bits(&ParamBank::new()));
    assert_eq!(
        bits(&plan.arrangement),
        bank_bits(&ParamBank::for_table(arrangement::params()))
    );
    // The same tracker, its track naming the patch it plays.
    let mut tracker = plan.tracker.clone().unsung();
    assert!(tracker.tracks[0].patch.is_some());
    tracker.tracks[0].patch = None;
    // Its notes are what the default's steps and hits make.
    let mut fresh = Tracker::default();
    fresh.settle();
    assert_eq!(tracker, fresh);
    crate::tracker::oracle::assert_notes_play_as_steps_did(&plan.tracker);
    assert_eq!(plan.modulation, crate::modulation::Modulation::default());
}

#[test]
fn a_new_session_reads_the_drone_in_its_material() {
    let plan = new_session().projection().clone();
    let today = Pool::with_drone();
    assert_eq!(plan.pool.materials.len(), 1);
    let (ours, theirs) = (&plan.pool.materials[0], &today.materials[0]);
    assert_eq!(
        (
            &ours.name,
            &ours.path,
            ours.octave,
            ours.trim_start,
            ours.trim_end,
            ours.root
        ),
        (
            &theirs.name,
            &theirs.path,
            theirs.octave,
            theirs.trim_start,
            theirs.trim_end,
            theirs.root
        )
    );
    assert_eq!(plan.pool.wires.material, Some(ours.id));
    assert_eq!(plan.pool.wires.grain, None, "a new patch has no cloud");
    assert_eq!(plan.generators, ["material"]);
}

/// The effect chain compiles to the bank today's palette code writes for the
/// same chain: the k-th of a kind is copy k.
#[test]
fn a_chain_compiles_as_the_palette_writes_it_today() {
    let mut doc = new_session();
    let patch = id(&doc, "/patches/patch");
    let ((), _) = doc
        .edit("Chain", |tx| {
            tx.add_effect(patch, Fx::Drive)?;
            let first = tx.add_effect(patch, Fx::Chorus)?;
            let second = tx.add_effect(patch, Fx::Chorus)?;
            tx.set_value(first, "chorus.mix", Value::Float(0.25))?;
            tx.set_value(second, "chorus.mix", Value::Float(0.75))?;
            tx.set_value(second, "chorus.on", Value::Bool(false))
        })
        .unwrap();

    let today = ParamBank::new();
    fx::add_to_chain(&today, Fx::Drive).unwrap();
    let a = fx::add_to_chain(&today, Fx::Chorus).unwrap();
    let b = fx::add_to_chain(&today, Fx::Chorus).unwrap();
    today.set_by_id(&fx::row_id(a, "chorus.mix"), 0.25);
    today.set_by_id(&fx::row_id(b, "chorus.mix"), 0.75);
    today.set_by_id(&fx::row_id(b, "chorus.on"), 0.0);

    assert_eq!(bits(&doc.projection().patch), bank_bits(&today));
}

#[test]
fn reordering_a_chain_moves_the_sound_with_the_place() {
    let mut doc = new_session();
    let patch = id(&doc, "/patches/patch");
    let ((first, second), _) = doc
        .edit("Chain", |tx| {
            let first = tx.add_effect(patch, Fx::Chorus)?;
            let second = tx.add_effect(patch, Fx::Chorus)?;
            tx.set_value(second, "chorus.mix", Value::Float(0.75))?;
            Ok((first, second))
        })
        .unwrap();
    doc.edit("Move", |tx| tx.set_order(patch, CHAIN, [second, first]))
        .unwrap();

    let plan = doc.projection();
    let copy0 = fx::POOL
        .iter()
        .position(|&(k, c)| k == Fx::Chorus && c == 0)
        .unwrap();
    let mix0 = index_of(&fx::row_id(copy0, "chorus.mix")).unwrap();
    assert_eq!(
        plan.patch[mix0], 0.75,
        "the first chorus in the chain is copy 0"
    );
    let order = fx::Order::sanitise(std::array::from_fn(|p| {
        plan.patch[index_of(&fx::order_id(p)).unwrap()]
    }));
    assert_eq!(order.len(), 2);
    assert_eq!(order.as_slice()[0] as usize, copy0);
}

#[test]
fn the_arrangement_chain_compiles_under_its_prefix() {
    let mut doc = new_session();
    let arr = id(&doc, "/arrangements/arrangement");
    let (delay, _) = doc
        .edit("Add Delay", |tx| tx.add_effect(arr, Fx::Delay))
        .unwrap();
    doc.edit("Set", |tx| {
        tx.set_value(delay, "delay.mix", Value::Float(0.5))
    })
    .unwrap();

    let today = ParamBank::for_table(arrangement::params());
    let mut order = fx::Order::EMPTY;
    let n = order.add(Fx::Delay).unwrap();
    for (p, v) in order.to_values().iter().enumerate() {
        today.set_by_id(&format!("{}{}", arrangement::PREFIX, fx::order_id(p)), *v);
    }
    today.set_by_id(
        &format!("{}{}", arrangement::PREFIX, fx::row_id(n, "delay.mix")),
        0.5,
    );
    assert_eq!(bits(&doc.projection().arrangement), bank_bits(&today));
    assert_eq!(
        bits(&doc.projection().patch),
        bank_bits(&ParamBank::new()),
        "the patch doesn't hear the arrangement's chain"
    );
}

/// Today's tracker, written into a tree and read back, is itself.
#[test]
fn a_tracker_round_trips_through_the_tree() {
    // A track's switch is the mode's, never the tree's, so it stays off here.
    let mut first = Track {
        length: 32,
        ..Track::default()
    };
    first.steps[0] = Step {
        on: true,
        pitch: -7,
        hold: HOLD_MAX,
        velocity: 40,
        nudge: 12,
    };
    // Early, which the first step can't be: nothing starts before its pattern.
    first.steps[2] = Step {
        on: true,
        nudge: -12,
        ..Step::default()
    };
    first.steps[STEPS - 1] = Step {
        on: true,
        ..Step::default()
    };
    // Off, but with a pitch kept for when it comes back on.
    first.steps[5] = Step {
        pitch: 12,
        ..Step::default()
    };
    let mut kit = Kit {
        on: true,
        tune: -3.0,
        decay: 1.3,
        ..Kit::default()
    };
    kit.lanes[1].hits[3] = VELOCITY_MAX;
    kit.lanes[2].hits[63] = 1;
    // A drums track between the melody tracks, and a blank one at the end.
    let drums = Track {
        length: 32,
        gain: 0.7,
        drums: Some(kit),
        ..Track::blank()
    };
    let tracker = Tracker {
        tempo: 87.0,
        swing: 0.12,
        tracks: vec![first, drums, Track::default(), Track::blank_drums()],
    };

    let registry = new_session().tree().registry().clone();
    let mut tree = Tree::new(registry);
    let (arr, _) = tree
        .edit("Arrangement", |tx| tx.add_arrangement(&tracker))
        .unwrap();
    let mut want = tracker.clone();
    want.settle();
    assert_eq!(read_tracker(tree.get(arr).unwrap()).unsung(), want);
}

#[test]
fn links_compile_to_the_records_that_build_a_mod_set_today() {
    let mut doc = new_session();
    let patch = id(&doc, "/patches/patch");
    let grain = section(&mut doc, "grain");
    let ((lfo, env), _) = doc
        .edit("Modulate", |tx| {
            let lfo = tx.add_lfo(patch)?;
            tx.set_value(lfo, "lfo.rate", Value::Float(2.0))?;
            tx.set_value(lfo, "lfo.shape", Value::Choice("sine".into()))?;
            let env = tx.add_mod_env(patch)?;
            let chorus = tx.add_effect(patch, Fx::Chorus)?;
            tx.link(grain, "grain.position", lfo, 0.2, 0.8)?;
            tx.link(chorus, "chorus.mix", env, 1.0, 0.0)?;
            tx.link(patch, "patch.hold", lfo, 0.0, 0.5)?;
            Ok((lfo, env))
        })
        .unwrap();

    let plan = doc.projection();
    let (lfo, env) = (plan.id_of(lfo).unwrap(), plan.id_of(env).unwrap());
    let m = &plan.modulation;
    assert_eq!(m.lfos.len(), 1);
    assert_eq!((m.lfos[0].id, m.lfos[0].rate), (lfo, 2.0));
    assert_eq!(m.lfos[0].shape, "sine");
    assert_eq!(m.envelopes.len(), 1);
    assert_eq!(m.envelopes[0].id, env);
    // A new envelope reads back as the pluck, its defaults being the tree's.
    let mut pluck = crate::modulation::new_envelope(env);
    pluck.name = m.envelopes[0].name.clone();
    assert_eq!(m.envelopes[0], pluck);

    let copy0 = fx::POOL
        .iter()
        .position(|&(k, c)| k == Fx::Chorus && c == 0)
        .unwrap();
    let chorus_row = fx::row_id(copy0, "chorus.mix");
    let links: Vec<_> = m
        .links
        .iter()
        .map(|(k, l)| (k.as_str(), l.source, l.lo, l.hi))
        .collect();
    let mut expected = vec![
        ("grain.position", lfo, 0.2, 0.8),
        (chorus_row.as_str(), env, 1.0, 0.0),
        ("patch.hold", lfo, 0.0, 0.5),
    ];
    expected.sort_by_key(|(k, ..)| *k);
    assert_eq!(links, expected);

    let (_, refused) = plan.mod_set();
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn a_node_keeps_its_runtime_id_and_a_new_one_never_reuses_one() {
    let mut doc = new_session();
    let patch = id(&doc, "/patches/patch");
    let grain = section(&mut doc, "grain");
    let (lfo, _) = doc.edit("Add LFO", |tx| tx.add_lfo(patch)).unwrap();
    let before = doc.projection().id_of(lfo).unwrap();

    doc.edit("Set", |tx| {
        tx.set_value(grain, "grain.size", Value::Float(80.0))
    })
    .unwrap();
    assert_eq!(doc.projection().id_of(lfo), Some(before));

    doc.edit("Remove", |tx| tx.remove(lfo)).unwrap();
    assert_eq!(doc.projection().id_of(lfo), None);
    let (again, _) = doc.edit("Add LFO", |tx| tx.add_lfo(patch)).unwrap();
    assert_ne!(doc.projection().id_of(again), Some(before));
}

#[test]
fn compiling_the_same_tree_twice_gives_the_same_plan() {
    let mut doc = new_session();
    let patch = id(&doc, "/patches/patch");
    doc.edit("Build", |tx| {
        let lfo = tx.add_lfo(patch)?;
        let reverb = tx.add_effect(patch, Fx::Reverb)?;
        tx.link(reverb, "reverb.mix", lfo, 0.0, 1.0)
    })
    .unwrap();
    let mut again = doc.projection().clone();
    compile(doc.tree(), &mut again);
    assert_eq!(&again, doc.projection());
}

#[test]
fn undo_recompiles() {
    let mut doc = new_session();
    let grain = section(&mut doc, "grain");
    let before = doc.projection().clone();
    doc.edit("Set", |tx| {
        tx.set_value(grain, "grain.size", Value::Float(80.0))
    })
    .unwrap();
    let size = index_of("grain.size").unwrap();
    assert_eq!(doc.projection().patch[size], 80.0);
    doc.undo().unwrap();
    assert_eq!(doc.projection(), &before);
}

/// Brake and reverse are played. Writing a compiled plan after an edit must
/// not lift a finger off the reel.
#[test]
fn writing_a_plan_leaves_a_held_brake_held() {
    let mut doc = new_session();
    let grain = section(&mut doc, "grain");
    let bank = ParamBank::new();
    let arr = ParamBank::for_table(arrangement::params());
    assert!(arr.set_by_id("arrangement.tape.brake", 1.0));
    assert!(arr.set_by_id("arrangement.tape.reverse", 1.0));

    doc.edit("Set", |tx| {
        tx.set_value(grain, "grain.size", Value::Float(80.0))
    })
    .unwrap();
    doc.projection().write_patch(&bank);
    doc.projection().write_arrangement(&arr);

    assert_eq!(arr.get_by_id("arrangement.tape.brake"), Some(1.0));
    assert_eq!(arr.get_by_id("arrangement.tape.reverse"), Some(1.0));
    assert_eq!(bank.get_by_id("grain.size"), Some(80.0));
    for def in PARAMS.iter() {
        if def.id != "grain.size" {
            assert_eq!(bank.get_by_id(def.id), Some(def.default), "{}", def.id);
        }
    }
    for def in arrangement::params()
        .iter()
        .filter(|d| !PLAYED.contains(&d.id))
    {
        assert_eq!(arr.get_by_id(def.id), Some(def.default), "{}", def.id);
    }
}

/// Writing a tracker writes only what changed: the same tracker again is no
/// edit, and a step made blank again leaves no node behind.
#[test]
fn writing_a_tracker_writes_only_what_differs() {
    let mut doc = new_session();
    let arr = id(&doc, "/arrangements/arrangement");
    let blank = doc.projection().tracker.clone();

    let mut t = blank.clone();
    t.tempo = 100.0;
    t.tracks[0].steps[7].pitch = 5;
    let (_, commit) = doc.edit("Steps", |tx| tx.write_tracker(arr, &t)).unwrap();
    assert!(commit.is_some());
    let mut want = t.clone();
    want.settle();
    assert_eq!(doc.projection().tracker.clone().unsung(), want.unsung());

    // The tracker as the session holds it, sent back: no edit.
    let held = doc.projection().tracker.clone();
    let (_, again) = doc
        .edit("Steps", |tx| tx.write_tracker(arr, &held))
        .unwrap();
    assert!(again.is_none(), "the same tracker is no edit");

    // Steps sent back as they were: the blank step's note goes, the rest stay.
    let mut cleared = held.clone();
    cleared.tracks[0].steps[7] = Step::default();
    doc.edit("Steps", |tx| tx.write_tracker(arr, &cleared))
        .unwrap();
    let mut back = doc.projection().tracker.clone();
    back.tempo = blank.tempo;
    assert_eq!(back.tracks[0].steps, blank.tracks[0].steps);
    assert_eq!(back.tracks[0].notes, blank.tracks[0].notes);
    let track = doc.tree().get(arr).unwrap().order(TRACKS)[0];
    assert!(track.child("8").is_none(), "a blank step leaves no node");
}

// Several patches (epic 10, story a).

fn first_track(doc: &Document<Shard>) -> NodeId {
    doc.tree()
        .at("/arrangements/arrangement")
        .and_then(|a| a.order(TRACKS).into_iter().next())
        .expect("a track")
        .id()
}

#[test]
fn a_new_session_has_one_patch_the_track_plays_named_patch_1() {
    let doc = new_session();
    let tree = doc.tree();
    let all = patches(tree);
    assert_eq!(all.len(), 1);
    assert_eq!(patch_name(&all[0], 0), "Patch 1");
    assert_eq!(track_patch(tree).map(|p| p.id()), Some(all[0].id()));
    assert_eq!(doc.projection().current, Some(all[0].id()));
}

#[test]
fn new_patches_go_at_the_end_of_the_order_and_count_on() {
    let mut doc = new_session();
    for _ in 0..10 {
        doc.edit("New Patch", |tx| tx.new_patch()).unwrap();
    }
    let names: Vec<String> = patches(doc.tree())
        .iter()
        .enumerate()
        .map(|(i, p)| patch_name(p, i))
        .collect();
    let want: Vec<String> = (1..=11).map(|n| format!("Patch {n}")).collect();
    assert_eq!(names, want, "Patch 10 comes after Patch 2");
    let order = doc.tree().at("/patches").unwrap().order(PATCH_ORDER).len();
    assert_eq!(order, 11, "every patch is in the order");
}

#[test]
fn a_new_patch_is_at_its_defaults_with_the_drone_in_its_material() {
    let mut doc = new_session();
    let (second, _) = doc.edit("New Patch", |tx| tx.new_patch()).unwrap();
    let mut plan = doc.projection().clone();
    let first = plan.pool.wires;
    assert!(plan.select(second));
    assert_eq!(bits(&plan.patch), bank_bits(&ParamBank::new()));
    assert_eq!(plan.modulation, crate::modulation::Modulation::default());
    assert_eq!(
        plan.pool.wires, first,
        "the drone, as the first patch has it"
    );
    assert!(plan.pool.wires.material.is_some() && plan.pool.wires.grain.is_none());
}

#[test]
fn the_plan_plays_the_patch_the_track_names_and_the_first_without_one() {
    let mut doc = new_session();
    let first = id(&doc, "/patches/patch");
    let (second, _) = doc.edit("New Patch", |tx| tx.new_patch()).unwrap();
    doc.edit("Set", |tx| {
        let grain = tx.section(second, "grain")?;
        tx.set_value(grain, "grain.size", Value::Float(80.0))
    })
    .unwrap();
    let size = index_of("grain.size").unwrap();
    assert_eq!(doc.projection().current, Some(first));
    assert_ne!(doc.projection().patch[size], 80.0, "the second is silent");

    let track = first_track(&doc);
    doc.edit("Plays", |tx| {
        tx.set_ref(track, TRACK_PATCH, Ref::here(second))
    })
    .unwrap();
    assert_eq!(doc.projection().current, Some(second));
    assert_eq!(doc.projection().patch[size], 80.0);

    doc.edit("Plays", |tx| tx.clear_ref(track, TRACK_PATCH))
        .unwrap();
    assert_eq!(
        doc.projection().current,
        Some(first),
        "no reference plays the first patch"
    );
}

#[test]
fn a_track_plays_only_a_patch() {
    let mut doc = new_session();
    let track = first_track(&doc);
    let drone = doc.tree().at("/materials").unwrap().order(POOL)[0].id();
    let r = doc.edit("Plays", |tx| {
        tx.set_ref(track, TRACK_PATCH, Ref::here(drone))
    });
    assert!(r.is_err(), "a track can't play a material");
}

#[test]
fn a_patch_missing_from_the_order_still_plays_and_the_next_added_lists_it() {
    // A file saved before patches had an order.
    let mut doc = new_session();
    let first = id(&doc, "/patches/patch");
    doc.edit("Unlist", |tx| {
        tx.set_order("/patches", PATCH_ORDER, Vec::<NodeId>::new())
    })
    .unwrap();
    assert_eq!(doc.projection().current, Some(first));
    let (second, _) = doc.edit("New Patch", |tx| tx.new_patch()).unwrap();
    let order: Vec<NodeId> = doc
        .tree()
        .at("/patches")
        .unwrap()
        .order(PATCH_ORDER)
        .iter()
        .map(|p| p.id())
        .collect();
    assert_eq!(order, vec![first, second]);
}

#[test]
fn every_patch_saves_and_opens_with_its_order_and_the_tracks_patch() {
    let mut doc = new_session();
    let (second, _) = doc.edit("New Patch", |tx| tx.new_patch()).unwrap();
    let track = first_track(&doc);
    doc.edit("Plays", |tx| {
        tx.set_ref(track, TRACK_PATCH, Ref::here(second))
    })
    .unwrap();
    let text = doc.tree().serialise();
    let (back, report) = Tree::load(&text, doc.tree().registry().clone()).unwrap();
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    let names: Vec<String> = patches(&back)
        .iter()
        .enumerate()
        .map(|(i, p)| patch_name(p, i))
        .collect();
    assert_eq!(names, ["Patch 1", "Patch 2"]);
    assert_eq!(track_patch(&back).map(|p| p.id()), Some(second));
}

// ---- notes (epic 63, story 4) ----

use super::notes;
use crate::tracker::Note as NoteRec;

fn track_node(doc: &Document<Shard>, place: usize) -> NodeId {
    doc.tree()
        .at("/arrangements/arrangement")
        .unwrap()
        .order(TRACKS)[place]
        .id()
}

fn notes_of(doc: &Document<Shard>, track: NodeId) -> Vec<NoteRec> {
    let node = doc.tree().get(track).unwrap();
    let lanes: Vec<NodeId> = lanes(node).iter().map(|l| l.id()).collect();
    notes::read_notes(notes::shown_pattern(node).unwrap(), &lanes)
}

fn write(doc: &mut Document<Shard>, f: impl FnOnce(&mut Tracker)) {
    let arr = id(doc, "/arrangements/arrangement");
    let mut t = doc.projection().tracker.clone();
    f(&mut t);
    doc.edit("Edit", |tx| tx.write_tracker(arr, &t)).unwrap();
}

/// A new session with its steps and hits cleared: the default tracks hold a
/// starting pattern.
fn blank_session() -> Document<Shard> {
    let mut doc = new_session();
    write(&mut doc, |t| {
        for track in &mut t.tracks {
            track.steps = vec![Step::default(); STEPS];
            for lane in track.drums.iter_mut().flat_map(|k| &mut k.lanes) {
                lane.hits = vec![0; STEPS];
            }
        }
    });
    doc
}

/// Notes a file or a script can hold and the steps can't: one held 22
/// sixteenths, and some between the grid's steps.
fn with_loose_notes(doc: &mut Document<Shard>, track: NodeId) {
    let pattern = notes::shown_pattern(doc.tree().get(track).unwrap())
        .unwrap()
        .id();
    doc.edit("Loose", |tx| {
        let long = tx.add_unique(pattern, NOTE, NOTE)?;
        tx.set_value(long, NOTE_LENGTH, Value::Int(22 * 240))?;
        tx.set_value(long, NOTE_PITCH, Value::Int(-12))?;
        // Beyond any step's reach: 100 ticks is 52 from the first step and
        // 140 from the second.
        for (start, pitch) in [(100, 3), (2 * 240 + 130, 4)] {
            let n = tx.add_unique(pattern, NOTE, NOTE)?;
            tx.set_value(n, NOTE_START, Value::Int(start))?;
            tx.set_value(n, NOTE_PITCH, Value::Int(pitch))?;
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_step_edit_keeps_every_note_it_did_not_touch_exactly() {
    let mut doc = blank_session();
    let track = track_node(&doc, 0);
    with_loose_notes(&mut doc, track);
    let before = notes_of(&doc, track);
    assert_eq!(before.len(), 3);
    // The long note shows as step 1, held to the limit, the others unseen.
    let shown = doc.projection().tracker.tracks[0].steps.clone();
    assert!(shown[0].on && shown[0].hold == HOLD_MAX && shown[0].pitch == -12);
    assert_eq!(shown.iter().filter(|s| **s != Step::default()).count(), 1);

    // Paint a step beside them, and change the long note's pitch.
    write(&mut doc, |t| {
        t.tracks[0].steps[8] = Step {
            on: true,
            ..Step::default()
        };
        t.tracks[0].steps[0].pitch = 7;
    });
    let after = notes_of(&doc, track);
    assert_eq!(after.len(), 4);
    for b in &before {
        let a = after
            .iter()
            .find(|a| a.node == b.node)
            .expect("it is still there");
        let want = if b.length == 22 * 240 {
            NoteRec { pitch: 7, ..*b }
        } else {
            *b
        };
        assert_eq!(*a, want, "only the pitch edit moved a note");
    }
    assert_eq!(after.iter().find(|n| n.start == 8 * 240).unwrap().length, 0);

    // Editing its hold is what sets its length.
    write(&mut doc, |t| t.tracks[0].steps[0].hold = 3);
    assert_eq!(
        notes_of(&doc, track)
            .iter()
            .find(|n| n.node == before[0].node || n.length == 3 * 240)
            .unwrap()
            .length,
        3 * 240
    );
    // Clearing a step removes its note, and only that one.
    write(&mut doc, |t| t.tracks[0].steps[8] = Step::default());
    assert_eq!(notes_of(&doc, track).len(), 3);
}

#[test]
fn a_step_switched_off_keeps_its_note_silent() {
    let mut doc = blank_session();
    let track = track_node(&doc, 0);
    let on = Step {
        on: true,
        pitch: 5,
        hold: 2,
        velocity: 70,
        nudge: 0,
    };
    write(&mut doc, |t| t.tracks[0].steps[3] = on);
    write(&mut doc, |t| t.tracks[0].steps[3].on = false);
    let n = notes_of(&doc, track);
    assert_eq!(n.len(), 1);
    assert!(!n[0].on);
    assert_eq!((n[0].pitch, n[0].length, n[0].velocity), (5, 480, 70));
    write(&mut doc, |t| t.tracks[0].steps[3].on = true);
    assert_eq!(doc.projection().tracker.tracks[0].steps[3], on);
}

#[test]
fn a_nudge_is_ticks_at_the_tempo_and_a_tempo_change_moves_no_note() {
    let mut doc = blank_session();
    let track = track_node(&doc, 0);
    write(&mut doc, |t| {
        t.tempo = 100.0;
        t.tracks[0].steps[2] = Step {
            on: true,
            nudge: -10,
            ..Step::default()
        };
    });
    // -10 ms at 100 bpm is -16 ticks.
    assert_eq!(notes_of(&doc, track)[0].start, 2 * 240 - 16);
    let before = notes_of(&doc, track);
    // Set Tempo sends the steps back as they were shown, at the new tempo.
    write(&mut doc, |t| t.tempo = 150.0);
    assert_eq!(
        notes_of(&doc, track),
        before,
        "a tempo change rewrites no note"
    );
    // Shown at the new tempo: the same ticks, fewer milliseconds.
    assert_eq!(doc.projection().tracker.tracks[0].steps[2].nudge, -7);
    // And sent back as shown, still no note moved.
    write(&mut doc, |_| {});
    assert_eq!(notes_of(&doc, track), before);
}

#[test]
fn the_first_step_cannot_start_before_its_pattern() {
    let mut doc = blank_session();
    let track = track_node(&doc, 0);
    write(&mut doc, |t| {
        t.tracks[0].steps[0] = Step {
            on: true,
            nudge: -12,
            ..Step::default()
        }
    });
    assert_eq!(notes_of(&doc, track)[0].start, 0);
}

#[test]
fn a_hit_is_a_note_naming_its_lane_and_a_loose_one_is_unseen() {
    let mut doc = blank_session();
    let drums = track_node(&doc, 1);
    let lanes: Vec<NodeId> = lanes(doc.tree().get(drums).unwrap())
        .iter()
        .map(|l| l.id())
        .collect();
    write(&mut doc, |t| {
        let kit = t.tracks[1].drums.as_mut().unwrap();
        kit.lanes[2].hits[4] = 90;
    });
    let hits: Vec<NoteRec> = notes_of(&doc, drums)
        .into_iter()
        .filter(|n| n.lane == Some(2))
        .collect();
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].start, hits[0].velocity), (4 * 240, 90));

    // A hit off the grid, on lane 2, shows on no step and survives an edit.
    let pattern = notes::shown_pattern(doc.tree().get(drums).unwrap())
        .unwrap()
        .id();
    doc.edit("Loose", |tx| {
        let n = tx.add_unique(pattern, NOTE, NOTE)?;
        tx.set_value(n, NOTE_START, Value::Int(5 * 240 + 100))?;
        tx.set_ref(n, NOTE_LANE, Ref::here(lanes[2]))
    })
    .unwrap();
    assert_eq!(
        doc.projection().tracker.tracks[1]
            .drums
            .as_ref()
            .unwrap()
            .lanes[2]
            .hits
            .iter()
            .filter(|h| **h != 0)
            .count(),
        1
    );
    write(&mut doc, |t| {
        t.tracks[1].drums.as_mut().unwrap().lanes[2].hits[4] = 0;
    });
    let left = notes_of(&doc, drums);
    assert!(
        left.iter().any(|n| n.start == 5 * 240 + 100),
        "the loose hit stays"
    );
    assert!(!left.iter().any(|n| n.start == 4 * 240 && n.lane == Some(2)));
}

#[test]
fn a_hit_names_a_lane_of_its_own_track_only() {
    let mut doc = blank_session();
    let drums = track_node(&doc, 1);
    let melody = track_node(&doc, 0);
    let lane = lanes(doc.tree().get(drums).unwrap())[0].id();
    let mel_pattern = notes::shown_pattern(doc.tree().get(melody).unwrap())
        .unwrap()
        .id();
    assert!(doc
        .edit("Hit", |tx| {
            let n = tx.add_unique(mel_pattern, NOTE, NOTE)?;
            tx.set_ref(n, NOTE_LANE, Ref::here(lane))
        })
        .is_err());
    let pattern = notes::shown_pattern(doc.tree().get(drums).unwrap())
        .unwrap()
        .id();
    assert!(doc
        .edit("Hit", |tx| {
            let n = tx.add_unique(pattern, NOTE, NOTE)?;
            tx.set_value(n, NOTE_VELOCITY, Value::Int(0))?;
            tx.set_ref(n, NOTE_LANE, Ref::here(lane))
        })
        .is_err());
}

#[test]
fn a_track_with_no_pattern_plays_sixteen_and_a_write_makes_one() {
    let mut doc = blank_session();
    let track = track_node(&doc, 0);
    let pattern = notes::shown_pattern(doc.tree().get(track).unwrap())
        .unwrap()
        .id();
    doc.edit("Strip", |tx| tx.remove(pattern)).unwrap();
    let t = &doc.projection().tracker.tracks[0];
    assert_eq!(t.length, 16);
    assert!(t.steps.iter().all(|s| *s == Step::default()));
    write(&mut doc, |t| t.tracks[0].steps[1].on = true);
    assert_eq!(notes_of(&doc, track).len(), 1);
}

// ---- notes are the truth (epic 63, story 5) ----

/// A session holding what steps can't: a bass note held 22 sixteenths, two
/// notes between the grid's steps, and drum hits off the grid on the kit's
/// lanes. The same session is `sketches/notes/long-and-off-grid.shard`.
fn long_and_off_grid(r: &crate::session_tests::Rig) {
    // Start from empty tracks: the default ones hold a starting pattern.
    let mut t = r.session.tracker();
    for track in &mut t.tracks {
        track.steps = vec![Step::default(); STEPS];
        for lane in track.drums.iter_mut().flat_map(|k| &mut k.lanes) {
            lane.hits = vec![0; STEPS];
        }
        // Drums that sound, and a tempo at which 22 sixteenths is 5.5 s.
        if let Some(kit) = &mut track.drums {
            kit.on = true;
        }
    }
    t.tempo = 60.0;
    r.session.set_tracker(t).unwrap();
    // A bass that holds each note for its length, so the long one is heard
    // long: an FM tone, gated by the note.
    for (id, value) in [
        ("material.on", 0.0),
        ("fm.on", 1.0),
        ("fm.freq", 55.0),
        ("fm.index", 2.0),
        ("patch.length", 2.0),
        ("env.on", 1.0),
        ("env.attack", 5.0),
        ("env.release", 80.0),
    ] {
        r.session.set_param(id, value).unwrap();
    }
    let (bass, drums, lanes) = r.session.read(|doc| {
        let (bass, drums) = (track_node(doc, 0), track_node(doc, 1));
        let lanes: Vec<NodeId> = lanes(doc.tree().get(drums).unwrap())
            .iter()
            .map(|l| l.id())
            .collect();
        (bass, drums, lanes)
    });
    let (bass_pattern, drum_pattern) = r.session.read(|doc| {
        let of = |t| {
            notes::shown_pattern(doc.tree().get(t).unwrap())
                .unwrap()
                .id()
        };
        (of(bass), of(drums))
    });
    r.session
        .edit("Loose notes", None, |tx| {
            let long = tx.add_unique(bass_pattern, NOTE, NOTE)?;
            tx.set_value(long, NOTE_LENGTH, Value::Int(22 * 240))?;
            tx.set_value(long, NOTE_PITCH, Value::Int(-12))?;
            // Beyond any step's reach: 100 ticks is 52 from the first step
            // and 140 from the second.
            for (start, pitch) in [(100, 3), (2 * 240 + 130, 4)] {
                let n = tx.add_unique(bass_pattern, NOTE, NOTE)?;
                tx.set_value(n, NOTE_START, Value::Int(start))?;
                tx.set_value(n, NOTE_PITCH, Value::Int(pitch))?;
            }
            // Two hits on the grid, and three that no step shows.
            for (start, lane, velocity) in [
                (0, 0, 127),
                (8 * 240, 1, 110),
                (5 * 240 + 100, 2, 90),
                (9 * 240 - 70, 2, 70),
                (13 * 240 + 120, 1, 100),
            ] {
                let n = tx.add_unique(drum_pattern, NOTE, NOTE)?;
                tx.set_value(n, NOTE_START, Value::Int(start))?;
                tx.set_value(n, NOTE_VELOCITY, Value::Int(velocity))?;
                tx.set_ref(n, NOTE_LANE, Ref::here(lanes[lane]))?;
            }
            Ok(())
        })
        .unwrap();
}

fn held(r: &crate::session_tests::Rig, track: usize) -> Vec<crate::tracker::Note> {
    r.session.tracker().tracks[track].notes.clone()
}

#[test]
fn notes_no_step_can_show_survive_every_edit_undo_and_save() {
    use crate::tracker::Edit;
    let dir = std::env::temp_dir().join(format!("shard-notes-truth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("loose.shard");
    let r = crate::session_tests::rig();
    long_and_off_grid(&r);
    r.session.save(&file).unwrap();
    let r = crate::session_tests::rig();
    r.session.open(&file).unwrap();
    let bass = held(&r, 0);
    let drums = held(&r, 1);
    assert_eq!((bass.len(), drums.len()), (3, 5));
    // Steps show the long note as step 1 and a hit by step, and no more.
    let shown = r.session.tracker();
    assert_eq!(shown.tracks[0].steps.iter().filter(|s| s.on).count(), 1);
    assert_eq!(shown.tracks[0].steps[0].hold, HOLD_MAX);

    // What the engine is handed is the notes: the long one at its length, the
    // others at their own ticks, off the grid.
    let play = shown.voice(0);
    let ticks: Vec<(u32, u32)> = play.events.iter().map(|e| (e.tick, e.length)).collect();
    assert_eq!(
        ticks,
        vec![(0, 22 * 240), (100, 0), (2 * 240 + 130, 0)],
        "each note at its own tick and length"
    );
    let slots = [0, 1, 2, 3];
    let (hits, _, _) = shown.kit(0, &slots).unwrap();
    let at: Vec<(u32, u8)> = hits.events.iter().map(|e| (e.tick, e.lane)).collect();
    assert_eq!(
        at,
        vec![
            (0, 0),
            (5 * 240 + 100, 2),
            (8 * 240, 1),
            (9 * 240 - 70, 2),
            (13 * 240 + 120, 1)
        ]
    );

    // A step edit beside them leaves them be.
    let mut next = r.session.tracker();
    next.tracks[0].steps[8].on = true;
    r.session.set_tracker(next).unwrap();
    let after = held(&r, 0);
    assert_eq!(after.len(), 4);
    for n in &bass {
        assert!(after.contains(n), "{n:?} is still as it was");
    }
    r.session.undo().unwrap();
    assert_eq!(held(&r, 0), bass, "undone, exactly");

    // Every whole-pattern edit: the long note keeps its length, the off-grid
    // ones their distance from their step, unless the edit is meant to move
    // them.
    for edit in [
        Edit::Transpose {
            semis: 3,
            bar: None,
        },
        Edit::Rotate { by: 2 },
        Edit::RepeatBar { from: 0 },
        Edit::ClearBar { bar: 1 },
        Edit::Duplicate,
    ] {
        r.session.edit_tracker(0, &edit).unwrap();
        let now = held(&r, 0);
        assert!(
            now.iter().any(|n| n.length == 22 * 240),
            "{edit:?} kept the long note"
        );
        assert!(
            now.iter().filter(|n| n.start % 240 == 100).count() >= 1,
            "{edit:?} kept a note 100 ticks off its step"
        );
        r.session.undo().unwrap();
        assert_eq!(held(&r, 0), bass, "{edit:?} undone, exactly");
    }

    // Saved and opened again, nothing moved.
    let again = dir.join("again.shard");
    r.session.save(&again).unwrap();
    let c = crate::session_tests::rig();
    c.session.open(&again).unwrap();
    assert_eq!(held(&c, 0), bass);
    assert_eq!(held(&c, 1), drums);
    std::fs::remove_dir_all(&dir).ok();
}

/// `sketches/notes/long-and-off-grid.shard`, the file to open in the window
/// to see a long note and off-grid hits. A check writes nothing: it holds the
/// committed file to what `long_and_off_grid` builds, note for note.
/// `SHARD_WRITE_SKETCHES=1 cargo test long_and_off_grid` rewrites it.
#[test]
fn the_long_and_off_grid_sketch_is_what_the_test_builds() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("sketches/notes/long-and-off-grid.shard");
    if std::env::var_os("SHARD_WRITE_SKETCHES").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let r = crate::session_tests::rig();
        long_and_off_grid(&r);
        r.session.save(&path).unwrap();
    }
    let want = crate::session_tests::rig();
    long_and_off_grid(&want);

    let have = crate::session_tests::rig();
    let report = have
        .session
        .open(&path)
        .expect("run with SHARD_WRITE_SKETCHES=1 to write it");
    assert!(report.unknown.is_empty() && report.refused.is_empty());
    for track in 0..2 {
        assert_eq!(held(&have, track), held(&want, track), "track {track}");
    }
    let bass = held(&have, 0);
    assert!(bass.iter().any(|n| n.length == 22 * 240));
}

// Patterns and clips (epic 64, story 3).

/// A pattern on `track`, `length` ticks long, with a note at `start`.
fn a_pattern(doc: &mut Document<Shard>, track: NodeId, length: u32, start: u32) -> NodeId {
    doc.edit("Pattern", |tx| {
        let p = tx.add_unique(track, PATTERN, PATTERN)?;
        tx.set_value(p, PATTERN_LENGTH, Value::Int(length.into()))?;
        let n = tx.add_unique(p, NOTE, NOTE)?;
        tx.set_value(n, NOTE_START, Value::Int(start.into()))?;
        Ok(p)
    })
    .unwrap()
    .0
}

/// A clip of `pattern` on `track`, in ticks.
fn a_clip(doc: &mut Document<Shard>, track: NodeId, pattern: NodeId, at: (u32, u32, u32)) {
    doc.edit("Clip", |tx| {
        let c = tx.add_unique(track, CLIP, CLIP)?;
        tx.set_value(c, CLIP_START, Value::Int(at.0.into()))?;
        tx.set_value(c, CLIP_LENGTH, Value::Int(at.1.into()))?;
        tx.set_value(c, CLIP_OFFSET, Value::Int(at.2.into()))?;
        tx.set_ref(c, CLIP_PATTERN, Ref::here(pattern))
    })
    .unwrap();
}

/// The ticks the melody track plays at, over its song.
fn plays(doc: &Document<Shard>) -> Vec<u32> {
    let song = doc.projection().tracker.voice(0);
    song.events.iter().map(|e| e.tick).collect()
}

/// A blank session whose melody track has no clip.
fn unclipped() -> (Document<Shard>, NodeId) {
    let mut doc = blank_session();
    let track = track_node(&doc, 0);
    let clips: Vec<NodeId> = notes::clips_of(doc.tree().get(track).unwrap())
        .iter()
        .map(|c| c.node)
        .collect();
    assert_eq!(clips.len(), 1, "a new track has one");
    doc.edit("Unclip", |tx| tx.remove(clips[0])).unwrap();
    assert!(plays(&doc).is_empty());
    (doc, track)
}

#[test]
fn a_clip_repeats_its_pattern_from_its_offset_and_is_cut_at_its_end() {
    let (mut doc, track) = unclipped();
    // Four steps long, a note on its second.
    let p = a_pattern(&mut doc, track, 960, 240);
    a_clip(&mut doc, track, p, (0, BAR_TICKS, 0));
    assert_eq!(plays(&doc), [240, 1200, 2160, 3120], "round four times");

    let (mut doc, track) = unclipped();
    let p = a_pattern(&mut doc, track, 3 * BAR_TICKS, 240);
    a_clip(&mut doc, track, p, (BAR_TICKS, 2 * BAR_TICKS, 0));
    assert_eq!(
        plays(&doc),
        [BAR_TICKS + 240],
        "cut before the pattern ends"
    );

    let (mut doc, track) = unclipped();
    let p = a_pattern(&mut doc, track, 2 * BAR_TICKS, BAR_TICKS + 240);
    a_clip(&mut doc, track, p, (0, 4 * BAR_TICKS, BAR_TICKS));
    assert_eq!(plays(&doc), [240, 2 * BAR_TICKS + 240]);
    assert_eq!(
        doc.projection().region,
        Some((0, 16)),
        "the timeline's, still"
    );

    // With no timeline the region runs to the last clip.
    let mut file: serde_json::Value = serde_json::from_str(&doc.tree().serialise()).unwrap();
    let nodes = file["nodes"].as_array_mut().unwrap();
    nodes.retain(|n| n["type"] != TIMELINE);
    let registry = doc.tree().registry().clone();
    let (tree, _) = Tree::load(&file.to_string(), registry).unwrap();
    let arr = arrangement_node(&tree).unwrap();
    assert_eq!(compile::read_region(arr), Some((0, 64)));
}

#[test]
fn two_patterns_on_one_track_play_where_their_clips_are_and_overlaps_play_both() {
    let (mut doc, track) = unclipped();
    let first = notes::shown_pattern(doc.tree().get(track).unwrap())
        .unwrap()
        .id();
    let a = a_pattern(&mut doc, track, BAR_TICKS, 0);
    let b = a_pattern(&mut doc, track, BAR_TICKS, 480);
    assert_ne!(first, a);
    a_clip(&mut doc, track, b, (BAR_TICKS, BAR_TICKS, 0));
    a_clip(&mut doc, track, a, (0, BAR_TICKS, 0));
    assert_eq!(plays(&doc), [0, BAR_TICKS + 480]);
    let shown = notes::shown_pattern(doc.tree().get(track).unwrap()).unwrap();
    assert_eq!(shown.id(), a, "the first clip's, not the first pattern");

    a_clip(&mut doc, track, b, (0, BAR_TICKS, 0));
    assert_eq!(plays(&doc), [0, 480, BAR_TICKS + 480]);
}

#[test]
fn a_clip_names_a_pattern_of_its_own_track_in_whole_bars() {
    let mut doc = blank_session();
    let (melody, drums) = (track_node(&doc, 0), track_node(&doc, 1));
    let other = notes::shown_pattern(doc.tree().get(drums).unwrap())
        .unwrap()
        .id();
    let own = notes::shown_pattern(doc.tree().get(melody).unwrap())
        .unwrap()
        .id();
    let mut refused = |pattern, start: u32| {
        doc.edit("Clip", |tx| {
            let c = tx.add_unique(melody, CLIP, CLIP)?;
            tx.set_value(c, CLIP_START, Value::Int(start.into()))?;
            tx.set_ref(c, CLIP_PATTERN, Ref::here(pattern))
        })
        .is_err()
    };
    assert!(refused(other, 0), "another track's pattern");
    assert!(refused(own, 240), "not a whole bar");
    assert!(!refused(own, BAR_TICKS));
}

#[test]
fn a_clip_whose_pattern_is_gone_loads_with_an_issue_and_plays_nothing() {
    let doc = new_session();
    let track = track_node(&doc, 0);
    assert!(!plays(&doc).is_empty());
    let clip = notes::clips_of(doc.tree().get(track).unwrap())[0].node;
    let mut file: serde_json::Value = serde_json::from_str(&doc.tree().serialise()).unwrap();
    for n in file["nodes"].as_array_mut().unwrap() {
        if n["id"] == clip.to_string() {
            n["refs"]["clip.pattern"] = serde_json::json!({
                "node": NodeId::from_u128(9_999).to_string(),
                "path": "/arrangements/arrangement/track/gone",
            });
        }
    }
    let registry = doc.tree().registry().clone();
    let (tree, report) = Tree::load(&file.to_string(), registry).unwrap();
    assert!(!report.issues.is_empty());
    let tracker = read_tracker(arrangement_node(&tree).unwrap());
    assert!(tracker.voice(0).events.is_empty());
}

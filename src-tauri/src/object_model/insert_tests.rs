//! A track's effects in the tree (epic 65, story b): the `insert-*` kinds,
//! what the tree refuses, what a track's values compile to, and the file.

use std::path::Path;

use rhizome_core::{NodeId, Tree, Value};
use rhizome_pom::{Document, MemoryStore};
use shard_dsp::fx::{self, Kind as Fx};
use shard_dsp::params::{index_of, PARAMS};

use super::*;
use crate::session_tests::rig;

/// A drums reverb and drive and a melody delay and two reverbs, saved.
const FIXTURE: &str = "tests/fixtures/track-effects.shard";
const DRUM_PATH: &str = "/arrangements/arrangement/drums";
const TRACK_PATH: &str = "/arrangements/arrangement/track";

fn new_session() -> Document<Shard> {
    Document::new(MemoryStore::default()).expect("Shard's model builds and seeds")
}

fn id(doc: &Document<Shard>, path: &str) -> NodeId {
    doc.tree()
        .at(path)
        .unwrap_or_else(|| panic!("no {path}"))
        .id()
}

fn add(doc: &mut Document<Shard>, owner: NodeId, kind: Fx) -> NodeId {
    doc.edit("Add", |tx| tx.add_effect(owner, kind)).unwrap().0
}

fn chain(doc: &Document<Shard>, owner: NodeId) -> Vec<NodeId> {
    doc.tree()
        .get(owner)
        .unwrap()
        .order(CHAIN)
        .iter()
        .map(|n| n.id())
        .collect()
}

/// Track `t`'s value for row `id`.
fn value(plan: &Plan, t: usize, id: &str) -> f32 {
    plan.track_values[t][index_of(id).unwrap_or_else(|| panic!("no row {id}"))]
}

fn load_tree(text: &str) -> (Tree, Plan, usize) {
    let registry = new_session().tree().registry().clone();
    let (tree, report) = Tree::load(text, registry).unwrap();
    let mut plan = Plan::default();
    compile(&tree, &mut plan);
    (tree, plan, report.issues.len())
}

fn load(text: &str) -> (Tree, Plan) {
    let (tree, plan, issues) = load_tree(text);
    assert_eq!(issues, 0);
    (tree, plan)
}

/// The pool instances track `t` runs, first to run first.
fn runs(plan: &Plan, t: usize) -> Vec<(Fx, u8)> {
    (0..fx::ORDER_LEN)
        .filter_map(|p| {
            let v = value(plan, t, &fx::order_id(p)) as usize;
            v.checked_sub(1).map(|n| fx::POOL[n])
        })
        .collect()
}

#[test]
fn the_palette_and_the_inserts_match_one_to_one() {
    let kinds = kinds();
    let named = |role: Role| {
        kinds
            .iter()
            .filter(|d| d.role == role)
            .map(|d| &d.node_type)
            .collect::<Vec<_>>()
    };
    let inserts = named(Role::Insert);
    assert_eq!(
        inserts.iter().map(|t| t.name()).collect::<Vec<_>>(),
        Fx::ALL.map(insert_type),
        "an insert for each palette kind, and nothing else"
    );
    for (kind, insert) in Fx::ALL.iter().zip(&inserts) {
        let effect = kinds
            .iter()
            .find(|d| d.node_type.name() == kind.name())
            .unwrap();
        let effect_type = &effect.node_type;
        let rows = |t: &rhizome_core::NodeType| format!("{:?}", t.values());
        assert_eq!(rows(insert), rows(effect_type), "{}", kind.name());
        assert_eq!(insert.label_text(), effect_type.label_text());
        assert_eq!(insert.summary_text(), effect_type.summary_text());
        assert_eq!(effect_kind(insert.name()), Some(*kind));
        assert_eq!(effect_kind(kind.name()), Some(*kind));
        assert!(insert.category_tag().is_none(), "no menu lists an insert");
    }
}

#[test]
fn effects_on_a_track_are_added_reordered_removed_and_undone() {
    for (path, place) in [(TRACK_PATH, 0), (DRUM_PATH, 1)] {
        let mut doc = new_session();
        let owner = id(&doc, path);
        assert_eq!(runs(doc.projection(), place), [], "a new track has none");

        let first = add(&mut doc, owner, Fx::Reverb);
        let delay = add(&mut doc, owner, Fx::Delay);
        let second = add(&mut doc, owner, Fx::Reverb);
        assert_eq!(
            doc.tree().get(first).unwrap().type_name(),
            "insert-reverb",
            "the track's name for it"
        );
        assert_eq!(
            runs(doc.projection(), place),
            [(Fx::Reverb, 0), (Fx::Delay, 0), (Fx::Reverb, 1)]
        );
        // An added effect is on and silent.
        assert_eq!(
            doc.tree().get(first).unwrap().value("reverb.on"),
            Some(Value::Bool(true))
        );
        assert_eq!(value(doc.projection(), place, "fx.0.drive.mix"), 0.0);
        doc.edit("Set", |tx| tx.put(second, "reverb.mix", Value::Float(0.75)))
            .unwrap();
        let mix = |doc: &Document<Shard>, k: usize| {
            let n = fx::POOL
                .iter()
                .position(|&p| p == (Fx::Reverb, k as u8))
                .unwrap();
            value(doc.projection(), place, &fx::row_id(n, "reverb.mix"))
        };
        assert_eq!((mix(&doc, 0), mix(&doc, 1)), (0.0, 0.75));
        assert_eq!(doc.projection().track_values.len(), 2);
        assert_eq!(
            runs(doc.projection(), 1 - place),
            [],
            "the other track has none"
        );

        // The k-th of a kind plays copy k, so the settings move with the node.
        doc.edit("Move Reverb", |tx| {
            tx.set_order(owner, CHAIN, vec![second, delay, first])
        })
        .unwrap();
        assert_eq!((mix(&doc, 0), mix(&doc, 1)), (0.75, 0.0));
        assert_eq!(
            instance_of(doc.tree(), second),
            instance_of_copy(Fx::Reverb, 0)
        );
        doc.undo().unwrap();
        assert_eq!(chain(&doc, owner), [first, delay, second]);

        doc.edit("Remove Delay", |tx| tx.remove(delay)).unwrap();
        assert_eq!(
            runs(doc.projection(), place),
            [(Fx::Reverb, 0), (Fx::Reverb, 1)]
        );
        doc.undo().unwrap();
        assert_eq!(chain(&doc, owner), [first, delay, second]);
        assert_eq!(runs(doc.projection(), place).len(), 3);
    }
}

fn instance_of_copy(kind: Fx, copy: u8) -> Option<usize> {
    fx::POOL.iter().position(|&p| p == (kind, copy))
}

#[test]
fn removing_a_track_takes_its_effects_and_undo_brings_both_back() {
    let mut doc = new_session();
    let drums = id(&doc, DRUM_PATH);
    let reverb = add(&mut doc, drums, Fx::Reverb);
    doc.edit("Remove Drums 1", |tx| tx.remove(drums)).unwrap();
    assert!(doc.tree().get(reverb).is_none());
    assert_eq!(doc.projection().track_values.len(), 1);
    doc.undo().unwrap();
    assert_eq!(chain(&doc, drums), [reverb]);
    assert_eq!(runs(doc.projection(), 1), [(Fx::Reverb, 0)]);
}

#[test]
fn a_track_holds_two_of_a_kind_and_sixteen_in_all() {
    let mut doc = new_session();
    let track = id(&doc, TRACK_PATH);
    for _ in 0..fx::COPIES {
        add(&mut doc, track, Fx::Reverb);
    }
    assert!(
        doc.edit("Add Reverb", |tx| tx.add_effect(track, Fx::Reverb))
            .is_err(),
        "a third reverb"
    );
    let mut rest = Fx::ALL
        .iter()
        .filter(|k| **k != Fx::Reverb)
        .flat_map(|k| [*k; fx::COPIES]);
    for kind in rest.by_ref().take(fx::ORDER_LEN - fx::COPIES) {
        add(&mut doc, track, kind);
    }
    let one_more = rest.next().expect("the palette is past sixteen");
    assert!(doc
        .edit("Add", |tx| tx.add_effect(track, one_more))
        .is_err());
}

#[test]
fn each_name_lives_only_where_it_belongs() {
    let mut doc = new_session();
    for (parent, kind) in [
        (TRACK_PATH, "reverb"),
        (DRUM_PATH, "reverb"),
        (TRACK_PATH, "filter"),
        ("/patches/patch", "insert-reverb"),
        ("/arrangements/arrangement", "insert-reverb"),
    ] {
        let owner = id(&doc, parent);
        let r = doc.edit("Add", |tx| {
            let node = tx.add(owner, kind, "stray")?;
            tx.append_to_order(owner, CHAIN, node)
        });
        assert!(r.is_err(), "a {kind} can't live in {parent}");
    }
    let track = id(&doc, TRACK_PATH);
    assert!(
        doc.edit("Add", |tx| tx.add(track, "insert-reverb", "stray"))
            .is_err(),
        "an effect outside the chain is refused"
    );
    // A link only from a global LFO, and only onto a number the effect has.
    let reverb = add(&mut doc, track, Fx::Reverb);
    let patch = id(&doc, "/patches/patch");
    let arrangement = id(&doc, "/arrangements/arrangement");
    let own = doc.edit("Add LFO", |tx| tx.add_lfo(patch)).unwrap().0;
    let global = doc.edit("Add LFO", |tx| tx.add_global_lfo()).unwrap().0;
    let master = add(&mut doc, arrangement, Fx::Reverb);
    for (target, key, source) in [
        (reverb, "reverb.mix", own),
        (reverb, "reverb.on", global),
        (reverb, "delay.mix", global),
        (master, "reverb.mix", global),
    ] {
        let r = doc.edit("Link", |tx| tx.link(target, key, source, 0.0, 1.0));
        assert!(r.is_err(), "{key}");
    }
    doc.edit("Link", |tx| tx.link(reverb, "reverb.mix", global, 0.0, 1.0))
        .unwrap();
}

#[test]
fn a_track_id_names_the_selected_tracks_effect() {
    let mut doc = new_session();
    let track = id(&doc, TRACK_PATH);
    let drums = id(&doc, DRUM_PATH);
    let mine = add(&mut doc, track, Fx::Reverb);
    let kits = add(&mut doc, drums, Fx::Reverb);
    let n = instance_of_copy(Fx::Reverb, 0).unwrap();
    let row = format!("{TRACK_PREFIX}{}", fx::row_id(n, "reverb.mix"));
    let at = |track| locate(doc.tree(), None, track, &row);
    assert_eq!(at(Some(0)), Some((mine, "reverb.mix".to_string())));
    assert_eq!(at(Some(1)), Some((kits, "reverb.mix".to_string())));
    assert_eq!(at(Some(2)), None, "no such track");
    assert_eq!(at(None), None, "no track selected");
    // `fx.` is still the patch's, which has no reverb.
    assert_eq!(
        locate(doc.tree(), None, Some(0), &fx::row_id(n, "reverb.mix")),
        None
    );
    for other in [
        format!("{TRACK_PREFIX}{}", fx::order_id(0)),
        format!("{TRACK_PREFIX}filter.cutoff"),
        format!("{TRACK_PREFIX}gain"),
    ] {
        assert_eq!(home(doc.tree(), None, Some(0), &other), None, "{other}");
    }
}

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)
}

#[test]
fn a_file_saved_with_track_effects_reopens_the_same() {
    let r = rig();
    let report = r.session.open(&fixture()).expect("the fixture opens");
    assert_eq!(report.unknown, Vec::<String>::new());
    let dir = std::env::temp_dir().join(format!("shard-inserts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("again.shard");
    r.session.save(&path).unwrap();
    let was = std::fs::read_to_string(fixture()).unwrap();
    let is = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(is, was);

    // And what it compiles to is what was written.
    let text = std::fs::read_to_string(fixture()).unwrap();
    let plan = load(&text).1;
    assert_eq!(
        runs(&plan, 0),
        [(Fx::Reverb, 0), (Fx::Delay, 0), (Fx::Reverb, 1)]
    );
    assert_eq!(runs(&plan, 1), [(Fx::Drive, 0), (Fx::Reverb, 0)]);
    let delay = instance_of_copy(Fx::Delay, 0).unwrap();
    assert_eq!(value(&plan, 0, &fx::row_id(delay, "delay.mix")), 0.5);
    assert_eq!(plan.track_values[0].len(), PARAMS.len());
    assert_eq!(
        plan.arrangement,
        new_session().projection().arrangement,
        "nothing of a track's reaches the arrangement's chain"
    );
}

/// A later Shard's effect on a track is a kind this one doesn't know: kept,
/// not played, and in nothing's way.
#[test]
fn a_kind_this_shard_does_not_know_stays_and_stops_nothing() {
    let text = std::fs::read_to_string(fixture())
        .unwrap()
        .replace("\"insert-drive\"", "\"insert-later\"");
    let (mut tree, _, issues) = load_tree(&text);
    assert_eq!(issues, 1);
    let drums = tree.at(DRUM_PATH).unwrap().id();
    tree.edit("Add", |tx| tx.add_effect(drums, Fx::Delay))
        .unwrap();
    let mut plan = Plan::default();
    compile(&tree, &mut plan);
    assert_eq!(runs(&plan, 1), [(Fx::Reverb, 0), (Fx::Delay, 0)]);
    assert!(tree.serialise().contains("insert-later"));
    assert_eq!(tree.at(DRUM_PATH).unwrap().order(CHAIN).len(), 3);
}

/// The same in a patch's chain and the arrangement's, whose effects have no
/// prefix to be told by. A kind this Shard does know is still refused there.
#[test]
fn an_unknown_effect_in_any_chain_stops_no_edit() {
    let mut doc = new_session();
    let patch = patches(doc.tree())[0].id();
    let arrangement = arrangement_node(doc.tree()).unwrap().id();
    for owner in [patch, arrangement] {
        add(&mut doc, owner, Fx::Drive);
        add(&mut doc, owner, Fx::Reverb);
    }
    let text = doc
        .tree()
        .serialise()
        .replace("\"type\": \"drive\"", "\"type\": \"later\"");
    let (mut tree, _, issues) = load_tree(&text);
    assert_eq!(issues, 2, "one in each chain");
    for owner in [patch, arrangement] {
        let before = tree.get(owner).unwrap().order(CHAIN).len();
        let added = tree
            .edit("Add", |tx| tx.add_effect(owner, Fx::Delay))
            .unwrap()
            .0;
        let mut order: Vec<NodeId> = tree
            .get(owner)
            .unwrap()
            .order(CHAIN)
            .iter()
            .map(|n| n.id())
            .collect();
        assert_eq!(order.len(), before + 1, "the unknown one keeps its place");
        order.rotate_right(1);
        tree.edit("Move", |tx| tx.set_order(owner, CHAIN, order))
            .unwrap();
        assert_eq!(tree.get(owner).unwrap().order(CHAIN)[0].id(), added);
        assert!(tree
            .get(owner)
            .unwrap()
            .order(CHAIN)
            .iter()
            .any(|n| n.type_name() == "later"));
    }
    let lfo = tree.edit("Add", |tx| tx.add_lfo(patch)).unwrap().0;
    assert!(tree
        .edit("Misplace", |tx| tx.set_order(patch, CHAIN, vec![lfo]))
        .is_err());
}

//! Global LFOs on a track's effects (epic 65, story f): what a link does in
//! the document and what the track's strip hears of it, through the audio
//! callback's own hand-offs.

use shard_dsp::params::index_of;
use shard_dsp::{ParamBank, Tap};

use crate::modulation::LinkRecord;
use crate::session::{PatchPlay, PlayMode};
use crate::session_tests::{rig, Rig};
use crate::strips_tests::{add, bits, peak, tapped, two_on_one_patch, Live};

/// Channels of `two_on_one_patch`'s places 0, 1 and 2.
const CHANNEL: [usize; 3] = [0, 8, 1];

/// Track `t`'s reverb, its Mix at `hand`. Answers the row's id.
fn reverb(r: &Rig, t: usize, hand: f32) -> String {
    let size = add(r, t, "reverb", "size");
    let mix = size.replace(".size", ".mix");
    r.session.set_param(&mix, hand).unwrap();
    mix
}

fn row(id: &str) -> usize {
    index_of(id.strip_prefix("track.").unwrap()).unwrap()
}

/// What track `t`'s strip plays for `id` now.
fn heard(live: &Live<'_>, r: &Rig, t: usize, id: &str) -> f32 {
    let out = ParamBank::new();
    let feed = r.voices.strips().nth(CHANNEL[t]).unwrap();
    live.e.publish_strip_heard(CHANNEL[t], &feed.bank, &out);
    out.get(row(id))
}

/// `heard` after each of `blocks` blocks.
fn moves(live: &mut Live<'_>, r: &Rig, t: usize, id: &str, blocks: usize) -> Vec<f32> {
    (0..blocks)
        .map(|_| {
            live.run(1);
            heard(live, r, t, id)
        })
        .collect()
}

fn spread(x: &[f32]) -> f32 {
    x.iter().fold(f32::MIN, |m, v| m.max(*v)) - x.iter().fold(f32::MAX, |m, v| m.min(*v))
}

/// A new global LFO fast enough to see in a fraction of a second.
fn global(r: &Rig) -> u64 {
    r.session.add_global_lfo().unwrap();
    let mut g = r.session.globals().last().unwrap().clone();
    g.rate = 4.0;
    g.shape = "sine".into();
    r.session.set_lfo(g.clone()).unwrap();
    g.id
}

fn link(r: &Rig, t: usize, id: &str, source: u64, lo: f32, hi: f32) {
    r.session.select_track(t).unwrap();
    r.session.link_param(id, source, lo, hi).unwrap();
}

fn links(r: &Rig, t: usize) -> Vec<LinkRecord> {
    r.session.plan().track_links[t].values().copied().collect()
}

#[test]
fn one_global_moves_two_tracks_and_a_drums_track_together() {
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.5);
    reverb(&r, 1, 0.5);
    reverb(&r, 2, 0.5);
    let g = global(&r);
    for t in 0..3 {
        link(&r, t, &id, g, 0.1, 0.9);
    }
    let mut live = Live::new(&r, Tap::Voice(0));
    live.play();
    let mut first = Vec::new();
    for _ in 0..60 {
        live.run(1);
        let all: Vec<f32> = (0..3).map(|t| heard(&live, &r, t, &id)).collect();
        assert_eq!(all[0], all[1]);
        assert_eq!(all[0], all[2]);
        first.push(all[0]);
    }
    assert!(spread(&first) > 0.5, "{first:?}");
}

#[test]
fn a_link_moves_only_its_own_tracks_effect() {
    // Both tracks play one patch and hold the same effect under one id.
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.3);
    assert_eq!(reverb(&r, 2, 0.3), id);
    let g = global(&r);
    link(&r, 2, &id, g, 0.0, 1.0);
    assert_eq!((links(&r, 0).len(), links(&r, 2).len()), (0, 1));
    let mut live = Live::new(&r, Tap::Voice(1));
    live.play();
    assert!(spread(&moves(&mut live, &r, 2, &id, 40)) > 0.5);
    assert_eq!(spread(&moves(&mut live, &r, 0, &id, 40)), 0.0);
    assert_eq!(heard(&live, &r, 0, &id), 0.3);

    // And in the sound: the other channel is what it was, to the bit.
    let sound = |linked: bool, tap: Tap| {
        let r = two_on_one_patch();
        let id = reverb(&r, 0, 0.3);
        reverb(&r, 2, 0.3);
        let g = global(&r);
        if linked {
            link(&r, 2, &id, g, 0.0, 1.0);
        }
        tapped(&r, tap, 60)
    };
    assert!(peak(&sound(false, Tap::Voice(1))) > 0.01);
    assert_eq!(
        bits(&sound(true, Tap::Voice(0))),
        bits(&sound(false, Tap::Voice(0)))
    );
    assert_ne!(
        bits(&sound(true, Tap::Voice(1))),
        bits(&sound(false, Tap::Voice(1)))
    );
}

#[test]
fn a_removed_lfo_leaves_the_hands_value_and_undo_restores_the_link() {
    let r = two_on_one_patch();
    let id = reverb(&r, 1, 0.35);
    let g = global(&r);
    link(&r, 1, &id, g, 0.6, 0.9);
    let mut live = Live::new(&r, Tap::Kit(0));
    live.play();
    assert!(moves(&mut live, &r, 1, &id, 20).iter().all(|v| *v > 0.5));
    // The knob keeps the hand's value under the link, and a turn of it.
    r.session.set_param(&id, 0.2).unwrap();
    assert!(moves(&mut live, &r, 1, &id, 4).iter().all(|v| *v > 0.5));

    r.session.remove_lfo(g).unwrap();
    assert!(links(&r, 1).is_empty());
    assert_eq!(moves(&mut live, &r, 1, &id, 4), [0.2; 4]);
    r.session.undo().unwrap();
    assert_eq!(links(&r, 1).len(), 1);
    let back = moves(&mut live, &r, 1, &id, 40);
    assert!(back.iter().all(|v| *v > 0.5) && spread(&back) > 0.1);

    // Unlinked is the same, and its own step.
    r.session.unlink_param(&id).unwrap();
    assert_eq!(moves(&mut live, &r, 1, &id, 4), [0.2; 4]);
    r.session.undo().unwrap();
    assert_eq!(links(&r, 1).len(), 1);
}

#[test]
fn a_track_follows_only_a_global_lfo_and_a_refusal_says_whose_it_is() {
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.5);
    r.session.add_lfo().unwrap();
    r.session.add_envelope().unwrap();
    let own = r.session.modulation().0;
    let steps = r.session.history_labels().0.len();
    for (source, name) in [
        (own.lfos[0].id, own.lfos[0].name.clone()),
        (own.envelopes[0].id, own.envelopes[0].name.clone()),
    ] {
        let why = r.session.link_param(&id, source, 0.0, 1.0).unwrap_err();
        assert!(why.contains(&name) && why.contains("global LFO"), "{why}");
        assert!(why.contains("the patch"), "{why}");
    }
    for kind in ["lfo", "envelope"] {
        let why = r.session.link_new(&id, kind, 0.0, 1.0).unwrap_err();
        assert!(why.contains("global LFO"), "{why}");
    }
    let g = global(&r);
    for id in ["track.fx.order.0", "track.filter.cutoff"] {
        assert!(r.session.link_param(id, g, 0.0, 1.0).is_err(), "{id}");
    }
    // A switch, and an effect the track doesn't hold.
    let on = id.replace(".mix", ".on");
    assert!(r.session.link_param(&on, g, 0.0, 1.0).is_err());
    r.session.select_track(1).unwrap();
    assert!(r.session.link_param(&id, g, 0.0, 1.0).is_err());
    assert!(r.session.link_new(&id, "global-lfo", 0.0, 1.0).is_err());
    assert_eq!(r.session.globals().len(), 1, "a refusal adds nothing");
    assert_eq!(r.session.history_labels().0.len(), steps + 2, "only global");
    assert!((0..3).all(|t| links(&r, t).is_empty()));
}

#[test]
fn a_new_global_from_the_menu_is_one_step() {
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.5);
    r.session.link_new(&id, "global-lfo", 0.2, 0.7).unwrap();
    let g = r.session.globals()[0].id;
    let want = LinkRecord {
        source: g,
        lo: 0.2,
        hi: 0.7,
    };
    assert_eq!(r.session.track_links().get(&id), Some(&want));
    // The window's are the selected track's.
    r.session.select_track(2).unwrap();
    assert!(r.session.track_links().is_empty());
    r.session.undo().unwrap();
    assert!(r.session.globals().is_empty() && links(&r, 0).is_empty());
}

#[test]
fn a_drag_on_a_range_is_one_step_and_two_tracks_are_two() {
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.5);
    reverb(&r, 2, 0.5);
    let g = global(&r);
    for t in [0, 2] {
        for hi in [0.6, 0.7, 0.8] {
            link(&r, t, &id, g, 0.1, hi);
        }
    }
    r.session.undo().unwrap();
    assert_eq!((links(&r, 0).len(), links(&r, 2).len()), (1, 0));
    assert_eq!(links(&r, 0)[0].hi, 0.8);
    r.session.undo().unwrap();
    assert!(links(&r, 0).is_empty());
}

#[test]
fn links_are_saved_and_open_again() {
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.5);
    reverb(&r, 1, 0.25);
    let g = global(&r);
    link(&r, 1, &id, g, 0.8, 0.2);
    let dir = std::env::temp_dir().join(format!("shard-strip-links-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("linked.shard");
    r.session.save(&file).unwrap();
    let other = rig();
    let report = other.session.open(&file).unwrap();
    assert!(report.unknown.is_empty() && report.refused.is_empty());
    let again = dir.join("again.shard");
    other.session.save(&again).unwrap();
    let read = |p| std::fs::read_to_string(p).unwrap();
    assert_eq!(read(&again), read(&file));
    std::fs::remove_dir_all(&dir).ok();
    let l = links(&other, 1);
    assert_eq!((l[0].lo, l[0].hi), (0.8, 0.2));
    assert_eq!(l[0].source, other.session.globals()[0].id);
    assert!(links(&other, 0).is_empty());
    let mut live = Live::new(&other, Tap::Kit(0));
    live.play();
    assert!(spread(&moves(&mut live, &other, 1, &id, 40)) > 0.3);
}

#[test]
fn a_removed_effect_or_track_takes_its_links_and_undo_brings_them_back() {
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.4);
    reverb(&r, 2, 0.4);
    let g = global(&r);
    link(&r, 0, &id, g, 0.6, 1.0);
    let mut live = Live::new(&r, Tap::Voice(0));
    live.play();

    let n: usize = id.split('.').nth(2).unwrap().parse().unwrap();
    r.session.fx_remove("track", n).unwrap();
    assert!(links(&r, 0).is_empty());
    live.run(4);
    r.session.undo().unwrap();
    live.run(1);
    assert!(moves(&mut live, &r, 0, &id, 20).iter().all(|v| *v > 0.55));

    // The third track moves up to the first's voice, and none of the first's
    // links reach its reverb, from the block it lands.
    r.session.remove_track(0).unwrap();
    assert_eq!(moves(&mut live, &r, 0, &id, 20), [0.4; 20]);
    r.session.undo().unwrap();
    assert_eq!(links(&r, 0).len(), 1);
    assert!(moves(&mut live, &r, 0, &id, 20).iter().all(|v| *v > 0.55));
    assert_eq!(moves(&mut live, &r, 2, &id, 20), [0.4; 20]);
}

#[test]
fn a_link_follows_its_effect_when_a_twin_before_it_goes() {
    // The second reverb of a kind plays copy 1 until the first goes, then
    // copy 0: its row id changes and its link goes with it.
    let r = two_on_one_patch();
    let first = reverb(&r, 0, 0.4);
    let second = reverb(&r, 0, 0.4);
    assert_ne!(first, second);
    let g = global(&r);
    link(&r, 0, &second, g, 0.6, 1.0);
    let mut live = Live::new(&r, Tap::Voice(0));
    live.play();
    live.run(4);
    assert_eq!(heard(&live, &r, 0, &first), 0.4);
    let n: usize = first.split('.').nth(2).unwrap().parse().unwrap();
    r.session.fx_remove("track", n).unwrap();
    assert!(r.session.track_links().contains_key(&first));
    assert!(moves(&mut live, &r, 0, &first, 10)
        .iter()
        .all(|v| *v > 0.55));
}

#[test]
fn the_window_is_told_the_selected_tracks_moving_values() {
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.4);
    reverb(&r, 1, 0.3);
    let g = global(&r);
    link(&r, 1, &id, g, 0.6, 1.0);
    let mut live = Live::new(&r, Tap::Kit(0));
    // Stopped, nothing has moved yet: the hand's value.
    live.run(4);
    assert_eq!(r.track_heard.get(row(&id)), 0.3);
    live.play();
    let seen: Vec<f32> = (0..40)
        .map(|_| {
            live.run(1);
            r.track_heard.get(row(&id))
        })
        .collect();
    assert!(spread(&seen) > 0.3 && seen.iter().all(|v| *v > 0.55));
    // The card's knob is still the hand's.
    assert_eq!(r.track.get(row(&id)), 0.3);
    // Stopped, it stays where it was left.
    live.e.set_playing(false);
    let at = r.track_heard.get(row(&id));
    let still = moves(&mut live, &r, 1, &id, 10);
    assert_eq!(spread(&still), 0.0);
    assert_eq!(still[0], at);
    r.session.select_track(0).unwrap();
    live.run(1);
    assert_eq!(r.track_heard.get(row(&id)), 0.4);
}

#[test]
fn play_starts_a_linked_effect_where_the_lfo_is() {
    // The first block runs on the moving value, not the hand's: a Mix the
    // hand has shut and the LFO holds open is wet from the first sample.
    let wet = |linked: bool| {
        let r = two_on_one_patch();
        let time = add(&r, 0, "delay", "time");
        let mix = time.replace(".time", ".mix");
        r.session.set_param(&time, 500.0).unwrap();
        r.session.set_param(&mix, 0.0).unwrap();
        if linked {
            let g = global(&r);
            link(&r, 0, &mix, g, 1.0, 1.0);
        }
        tapped(&r, Tap::Voice(0), 20)
    };
    assert!(peak(&wet(false)) > 0.01);
    assert_eq!(
        peak(&wet(true)),
        0.0,
        "all delay, and nothing has come back"
    );
}

#[test]
fn the_patch_on_its_own_has_no_tracks_links() {
    let loops = |linked: bool| {
        let r = two_on_one_patch();
        let id = reverb(&r, 0, 0.5);
        let g = global(&r);
        if linked {
            link(&r, 0, &id, g, 0.0, 1.0);
        }
        let patch = r.session.tracker().tracks[0].patch.unwrap();
        r.session.select_patch(patch).unwrap();
        r.session.set_play_mode(PlayMode::Patch(PatchPlay::Loop));
        assert_eq!(r.voices.shown_strip(), None);
        assert!(r.session.track_links().is_empty());
        r.render(48_000.0, 0.5)
    };
    let without = loops(false);
    assert!(peak(&without) > 0.01);
    assert_eq!(bits(&loops(true)), bits(&without));
}

#[test]
fn links_wait_for_the_track_they_are_for() {
    // The command thread hands over the next track's links, then its arrival:
    // a block between the two must leave them for the track that lands.
    let r = two_on_one_patch();
    let id = reverb(&r, 0, 0.4);
    let g = global(&r);
    let mut live = Live::new(&r, Tap::Voice(0));
    live.play();
    live.run(4);
    let strip = &r.voices.voice[0].strip;
    let placed = strip.placed.load(std::sync::atomic::Ordering::Acquire);
    let mut set = shard_dsp::ModSet::empty();
    let row = id.strip_prefix("track.").unwrap();
    set.link_global(row, g, 0.6, 1.0).unwrap();
    *strip.mod_swap.lock().unwrap() = Some((placed + 1, set));
    assert_eq!(moves(&mut live, &r, 0, &id, 4), [0.4; 4]);
    strip
        .placed
        .store(placed + 1, std::sync::atomic::Ordering::Release);
    assert!(moves(&mut live, &r, 0, &id, 10).iter().all(|v| *v > 0.55));

    // And a track landing whose links are late plays its hand's values, not
    // the last track's links.
    strip
        .placed
        .store(placed + 2, std::sync::atomic::Ordering::Release);
    assert_eq!(moves(&mut live, &r, 0, &id, 4), [0.4; 4]);
}

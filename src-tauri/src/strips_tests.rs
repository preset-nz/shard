//! A track's effects played (epic 65, story c): what the session hands each
//! channel's strip, and what is heard of it through the audio callback's own
//! hand-offs.

use shard_dsp::{fx, Engine, Tap};

use crate::session::{PatchPlay, PlayMode};
use crate::session_tests::{rig, Rig};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
/// Blocks in about half a second.
const HALF: usize = 94;

/// A new session with two melody tracks on one patch and its drums track:
/// places 0, 1 (the drums) and 2, on voice 0, kit 0 and voice 1.
pub(crate) fn two_on_one_patch() -> Rig {
    let r = rig();
    r.session.add_track(false).unwrap();
    let first = r.session.tracker().tracks[0].patch.unwrap();
    r.session.set_track_patch(2, first).unwrap();
    sound(&r);
    r
}

/// A note or a hit on every track's first step.
fn sound(r: &Rig) {
    let mut t = r.session.tracker();
    for track in &mut t.tracks {
        match &mut track.drums {
            Some(kit) => {
                kit.on = true;
                kit.lanes[0].hits[0] = 100;
            }
            None => track.steps[0].on = true,
        }
    }
    r.session.set_tracker(t).unwrap();
}

/// Gives track `t` an effect at full Mix, leaving it selected. Answers the
/// id of its `row`.
pub(crate) fn add(r: &Rig, t: usize, kind: &str, row: &str) -> String {
    r.session.select_track(t).unwrap();
    let n = r.session.fx_add("track", kind).unwrap();
    let id = |row: &str| format!("track.{}", fx::row_id(n, &format!("{kind}.{row}")));
    r.session.set_param(&id("mix"), 1.0).unwrap();
    id(row)
}

/// The session in an engine of its own, block by block.
pub(crate) struct Live<'r> {
    r: &'r Rig,
    pub(crate) e: Engine,
    held: crate::Held,
    out: [f32; BLOCK * 2],
}

impl<'r> Live<'r> {
    pub(crate) fn new(r: &'r Rig, tap: Tap) -> Self {
        let mut e = Engine::new(SR, 128);
        e.set_tap(Some(tap));
        Self {
            r,
            e,
            held: crate::Held::new(),
            out: [0.0; BLOCK * 2],
        }
    }

    /// `blocks` blocks: what was tapped.
    pub(crate) fn run(&mut self, blocks: usize) -> Vec<f32> {
        let mut all = Vec::with_capacity(blocks * BLOCK * 2);
        for _ in 0..blocks {
            self.r.block(&mut self.e, &mut self.out, &mut self.held);
            all.extend_from_slice(self.e.tapped());
        }
        all
    }

    /// Stopped until every strip has started, then playing.
    pub(crate) fn play(&mut self) {
        self.run(1);
        while self.e.strips_starting() {
            self.run(1);
        }
        self.e.set_playing(true);
    }
}

/// `blocks` of one channel, from stopped.
pub(crate) fn tapped(r: &Rig, tap: Tap, blocks: usize) -> Vec<f32> {
    let mut live = Live::new(r, tap);
    live.play();
    live.run(blocks)
}

pub(crate) fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, s| m.max(s.abs()))
}

pub(crate) fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|s| s.to_bits()).collect()
}

#[test]
fn a_reverb_on_one_of_two_tracks_on_one_patch_is_heard_on_that_one() {
    // An engine takes its materials from the session once, so a new session
    // for each.
    let heard = |voice: usize, reverb: bool| {
        let r = two_on_one_patch();
        if reverb {
            add(&r, 2, "reverb", "size");
        }
        tapped(&r, Tap::Voice(voice), HALF)
    };
    let first = heard(0, false);
    assert!(peak(&first) > 0.01, "the track sounds");
    assert_eq!(bits(&heard(0, true)), bits(&first));
    let second = heard(1, false);
    assert!(peak(&second) > 0.01, "the other sounds too");
    assert_ne!(bits(&heard(1, true)), bits(&second));
}

#[test]
fn a_take_of_a_track_has_its_effects_in_it() {
    // What a take records is the channel's tap (`record_start`).
    let dry = two_on_one_patch();
    let wet = two_on_one_patch();
    add(&wet, 1, "reverb", "size");
    let kit = tapped(&dry, Tap::Kit(0), HALF);
    assert!(peak(&kit) > 0.01);
    assert_ne!(bits(&tapped(&wet, Tap::Kit(0), HALF)), bits(&kit));
}

#[test]
fn a_delay_follows_its_track_down_a_voice() {
    let r = two_on_one_patch();
    let time = add(&r, 2, "delay", "time");
    r.session.set_param(&time, 500.0).unwrap();
    assert!(r
        .voice(1)
        .strip
        .on
        .load(std::sync::atomic::Ordering::Acquire));
    let mut live = Live::new(&r, Tap::Voice(0));
    live.play();
    assert!(peak(&live.run(HALF)) > 0.01, "track 1, dry");
    r.session.remove_track(0).unwrap();
    // The delay is all wet: voice 0, now the second track's, fades what it
    // was and says nothing until the first repeat.
    let after = live.run(40);
    assert_eq!(
        peak(&after[BLOCK * 4..]),
        0.0,
        "it is the delayed track now"
    );
    assert!(peak(&live.run(200)) > 0.01, "and its repeats come");
    assert!(!r
        .voice(1)
        .strip
        .on
        .load(std::sync::atomic::Ordering::Acquire));
}

#[test]
fn a_removed_drums_track_rings_out_through_its_effects() {
    let after = |reverb: bool| {
        let r = two_on_one_patch();
        if reverb {
            add(&r, 1, "reverb", "size");
        }
        let mut live = Live::new(&r, Tap::Kit(0));
        live.play();
        live.run(8);
        r.session.remove_track(1).unwrap();
        live.run(HALF * 2)
    };
    let late = |x: &[f32]| peak(&x[x.len() / 2..]);
    assert!(late(&after(true)) > 10.0 * late(&after(false)).max(1e-6));
}

#[test]
fn the_patch_on_its_own_is_heard_without_any_tracks_effects() {
    let loops = |effects: bool| {
        let r = two_on_one_patch();
        if effects {
            add(&r, 0, "reverb", "size");
            add(&r, 1, "delay", "time");
        }
        let patch = r.session.tracker().tracks[0].patch.unwrap();
        r.session.select_patch(patch).unwrap();
        r.session.set_play_mode(PlayMode::Patch(PatchPlay::Loop));
        r.render(SR, 1.0)
    };
    let without = loops(false);
    assert!(peak(&without) > 0.01);
    assert_eq!(bits(&loops(true)), bits(&without));
}

#[test]
fn the_audition_takes_no_effects_from_the_eighth_track() {
    let r = rig();
    for _ in 0..7 {
        r.session.add_track(false).unwrap();
    }
    add(&r, 8, "delay", "time");
    let on = || {
        r.voice(7)
            .strip
            .on
            .load(std::sync::atomic::Ordering::Acquire)
    };
    assert!(on(), "the eighth melody track is on voice 7");
    r.session.remove_track(8).unwrap();
    let new = r.session.new_patch().unwrap();
    r.session.select_patch(new).unwrap();
    assert!(!on(), "a patch no track plays is auditioned there, dry");
}

#[test]
fn effects_arriving_while_playing_are_never_heard_dry() {
    // As opening a file mid-play: every channel's effects at once, a channel
    // a block.
    let r = two_on_one_patch();
    for t in 0..3 {
        let time = add(&r, t, "delay", "time");
        r.session.set_param(&time, 500.0).unwrap();
    }
    let dir = std::env::temp_dir().join(format!("shard-strips-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("wet.shard");
    r.session.save(&file).unwrap();
    for tap in [Tap::Voice(0), Tap::Voice(1), Tap::Kit(0)] {
        let other = rig();
        let mut live = Live::new(&other, tap);
        live.play();
        live.run(20);
        other.session.open(&file).unwrap();
        let after = live.run(60);
        // Past the 5 ms the channel takes to fade out.
        assert_eq!(peak(&after[BLOCK * 4..]), 0.0, "{tap:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_render_has_every_tracks_effects_from_the_first_sample() {
    // A channel a block starts its effects, and a render has no stopped
    // blocks of its own. The last channel's hit on the first sample must
    // reach its delay whether eleven others have effects to start or none.
    let render = |others: bool| {
        let r = rig();
        for _ in 0..7 {
            r.session.add_track(false).unwrap();
        }
        for _ in 0..3 {
            r.session.add_track(true).unwrap();
        }
        for t in if others { 0..12 } else { 11..12 } {
            let time = add(&r, t, "delay", "time");
            r.session.set_param(&time, 500.0).unwrap();
        }
        // Only the last track, on kit 3, has anything to play.
        let mut tracker = r.session.tracker();
        for track in &mut tracker.tracks {
            track.steps.iter_mut().for_each(|s| s.on = false);
        }
        let kit = tracker.tracks[11].drums.as_mut().unwrap();
        kit.on = true;
        kit.lanes[0].hits[0] = 100;
        r.session.set_tracker(tracker).unwrap();
        r.render(SR, 1.0)
    };
    let alone = render(false);
    assert_eq!(peak(&alone[..(SR * 0.4) as usize * 2]), 0.0, "all wet");
    assert!(peak(&alone) > 0.01, "and it repeats");
    assert_eq!(bits(&render(true)), bits(&alone));
}

#[test]
fn a_drag_on_a_tracks_knob_is_one_step_and_two_tracks_are_two() {
    let r = two_on_one_patch();
    let a = add(&r, 0, "reverb", "size");
    let b = add(&r, 2, "reverb", "size");
    assert_eq!(a, b, "both tracks' ids read the same");
    let size = |t: usize| {
        r.session.select_track(t).unwrap();
        let row = shard_dsp::params::index_of(a.strip_prefix("track.").unwrap()).unwrap();
        r.track.get(row)
    };
    let was = size(0);
    for (track, values) in [(0, [0.1, 0.2]), (2, [0.3, 0.4])] {
        r.session.select_track(track).unwrap();
        for v in values {
            r.session.set_param(&a, v).unwrap();
        }
    }
    assert_eq!(r.session.history().0.as_deref(), Some("Set Size"));
    r.session.undo().unwrap();
    assert_eq!((size(0), size(2)), (0.2, was));
    r.session.undo().unwrap();
    assert_eq!(size(0), was);
}

#[test]
fn a_track_knob_with_nothing_behind_it_moves_nothing() {
    let r = two_on_one_patch();
    let id = add(&r, 0, "reverb", "size");
    r.session.select_track(2).unwrap();
    assert_eq!(r.session.set_param(&id, 0.3), Ok(()), "no reverb there");
    let patch = r.session.tracker().tracks[0].patch.unwrap();
    r.session.select_patch(patch).unwrap();
    assert_eq!(r.session.set_param(&id, 0.3), Ok(()), "no track selected");
    assert!(r.session.set_param("track.filter.cutoff", 1.0).is_err());
    assert!(r.session.fx_add("track", "reverb").is_err(), "no track");
}

#[test]
fn a_tracks_effects_are_moved_and_removed() {
    let r = two_on_one_patch();
    r.session.select_track(1).unwrap();
    let reverb = r.session.fx_add("track", "reverb").unwrap();
    r.session.fx_add("track", "delay").unwrap();
    let order = || {
        (0..2)
            .map(|p| {
                let row = shard_dsp::params::index_of(&fx::order_id(p)).unwrap();
                r.voices.kits[0].strip.bank.get(row) as usize
            })
            .collect::<Vec<_>>()
    };
    let before = order();
    assert!(r.session.fx_move("track", reverb, 1).unwrap().is_some());
    assert_eq!(order(), [before[1], before[0]]);
    r.session.fx_remove("track", reverb).unwrap();
    assert_eq!(order(), [before[1], 0]);
}

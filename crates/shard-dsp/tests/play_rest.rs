//! Play under the steps: nothing sounds until a step does. A patch without
//! them still starts its note on Play.

use shard_dsp::{Alone, Engine, ParamBank, StepParams, VOICES};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
/// The fifth step, at 120 bpm: where the late first note lands, in frames.
const FIRST_NOTE: usize = 4 * 6_000;

const LOOP: f32 = 0.0;
const SAMPLE: f32 = 1.0;
const HOLD: f32 = 2.0;

/// The generators that need no sample, and the cloud, which needs one.
const GENERATORS: [&str; 4] = ["fm", "noise", "dust", "grain"];

fn patch(generator: &str, length: f32) -> ParamBank {
    let bank = ParamBank::new();
    bank.set_by_id("material.on", 0.0);
    bank.set_by_id(&format!("{generator}.on"), 1.0);
    bank.set_by_id("patch.length", length);
    bank.set_by_id("patch.hold", 2_000.0);
    bank
}

fn steps(pattern: u64) -> StepParams {
    StepParams {
        on: true,
        pattern,
        ..Default::default()
    }
}

fn engine(pattern: u64) -> Engine {
    let mut e = Engine::new(SR, 64);
    e.set_source(
        (0..48_000)
            .map(|i| (i as f32 * 220.0 * core::f32::consts::TAU / SR).sin())
            .collect(),
    );
    e.set_steps(steps(pattern));
    e
}

/// `frames` more frames, interleaved.
fn run(e: &mut Engine, bank: &ParamBank, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    for block in out.chunks_mut(BLOCK * 2) {
        e.process_block(block, bank);
    }
    out
}

/// The first frame that is not an exact zero.
fn onset(x: &[f32]) -> Option<usize> {
    x.iter().position(|s| *s != 0.0).map(|i| i / 2)
}

/// Silent up to the late first note, and sounding from it.
#[track_caller]
fn waits_for_the_note(out: &[f32], what: &str) {
    let at = onset(out).unwrap_or_else(|| panic!("{what}: the note never sounded"));
    assert!(at >= FIRST_NOTE, "{what}: sound at frame {at}");
    assert!(at < FIRST_NOTE + 2_400, "{what}: late, at frame {at}");
}

#[test]
fn hold_is_silent_until_the_first_note() {
    for g in GENERATORS {
        let mut e = engine(1 << 4);
        e.set_playing(true);
        let out = run(&mut e, &patch(g, HOLD), FIRST_NOTE + 6_000);
        waits_for_the_note(&out, g);
    }
}

#[test]
fn sample_is_silent_until_the_first_note() {
    for g in GENERATORS {
        let mut e = engine(1 << 4);
        e.set_playing(true);
        let out = run(&mut e, &patch(g, SAMPLE), FIRST_NOTE + 6_000);
        waits_for_the_note(&out, g);
    }
}

/// Stop leaves the note clock where it was, so the next Play must not carry
/// the old note on.
#[test]
fn play_again_does_not_resume_the_note_stop_cut() {
    for length in [HOLD, SAMPLE] {
        for g in GENERATORS {
            let bank = patch(g, length);
            let mut e = engine(1 << 4);
            e.set_playing(true);
            run(&mut e, &bank, FIRST_NOTE + 6_000);
            e.set_playing(false);
            run(&mut e, &bank, 4_800);
            e.set_playing(true);
            let mut out = run(&mut e, &bank, FIRST_NOTE + 6_000);
            // The limiter's look-ahead still holds the last millisecond from
            // before Stop, which is not this Play's sound.
            out[..e.latency() * 2].fill(0.0);
            waits_for_the_note(&out, &format!("{g}, length {length}"));
        }
    }
}

#[test]
fn a_voice_woken_between_notes_waits_for_its_own() {
    for length in [HOLD, SAMPLE] {
        for g in GENERATORS {
            let bank = patch(g, length);
            let idle = ParamBank::new();
            let banks: [&ParamBank; VOICES] =
                std::array::from_fn(|i| if i == 1 { &bank } else { &idle });
            let mut e = engine(0);
            e.set_voice_source(1, vec![0.5; 48_000]);
            e.set_voice_steps(1, steps(1 << 4));
            e.set_playing(true);
            let mut out = vec![0.0; (FIRST_NOTE + 6_000) * 2];
            for (i, block) in out.chunks_mut(BLOCK * 2).enumerate() {
                if i == 10 {
                    e.set_voice_active(1, true);
                }
                e.process_voices(block, &banks);
            }
            waits_for_the_note(&out, &format!("{g}, length {length}"));
        }
    }
}

/// `restart_pass` marks a note to start, as Play does.
#[test]
fn a_restarted_pass_waits_for_the_note_too() {
    let bank = patch("fm", HOLD);
    let mut e = engine(1 << 4);
    e.set_playing(true);
    run(&mut e, &bank, 4_800);
    e.restart_pass();
    let out = run(&mut e, &bank, FIRST_NOTE - 4_800 + 6_000);
    let at = onset(&out).expect("the note never sounded");
    assert!(at >= FIRST_NOTE - 4_800, "sound at frame {at}");
}

/// A step on the very first frame sounds as the same patch does on its own:
/// at once, and as one note, not one and a retrigger.
#[test]
fn a_step_on_the_first_frame_sounds_at_once() {
    for length in [HOLD, SAMPLE] {
        for g in GENERATORS {
            let bank = patch(g, length);
            let mut stepped = engine(1);
            stepped.set_playing(true);
            let stepped = run(&mut stepped, &bank, 4_800);
            let mut alone = engine(0);
            alone.set_steps(StepParams::default());
            alone.set_playing(true);
            let alone = run(&mut alone, &bank, 4_800);
            assert!(onset(&alone).is_some_and(|f| f < 2_400), "{g}");
            assert!(stepped == alone, "{g}, length {length}");
        }
    }
}

/// Without steps, Play starts the patch's note, however it plays alone.
#[test]
fn a_patch_without_steps_starts_on_play() {
    for alone in [Alone::Song, Alone::Loop, Alone::Once] {
        for length in [LOOP, SAMPLE, HOLD] {
            for g in GENERATORS {
                // Once through, Loop is a pass of the sample, and FM, noise
                // and dust have played it from the first frame too.
                let bank = patch(g, length);
                let mut e = engine(0);
                e.set_steps(StepParams::default());
                e.set_alone(alone);
                for _ in 0..2 {
                    e.set_playing(true);
                    let out = run(&mut e, &bank, 4_800);
                    assert!(
                        onset(&out).is_some_and(|f| f < 2_400),
                        "{g}, length {length}, {alone:?}: {:?}",
                        onset(&out)
                    );
                    e.set_playing(false);
                    run(&mut e, &bank, 4_800);
                }
            }
        }
    }
}

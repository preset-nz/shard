//! A strip on every channel (epic 65, story a): a channel's own effects,
//! before its dip, gates and fader.

use shard_dsp::arrangement;
use shard_dsp::duck::{Duck, Key};
use shard_dsp::fx::{self, Kind};
use shard_dsp::kit::{KitParams, KitPattern};
use shard_dsp::steps::StepParams;
use shard_dsp::{Alone, Engine, Mix, ParamBank, Tap, CHANNELS, VOICES};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
/// The first kit's channel.
const KIT: usize = VOICES;

const MUTE: Mix = Mix {
    mute: true,
    solo: false,
    solo_safe: false,
};

fn tone(hz: f32) -> Vec<f32> {
    (0..SR as usize)
        .map(|i| (core::f32::consts::TAU * hz * i as f32 / SR).sin())
        .collect()
}

fn transport() -> StepParams {
    StepParams {
        on: true,
        tempo_bpm: 120.0,
        ..Default::default()
    }
}

/// Voices `active` looping free, each its own tone (or all the same), the
/// first kit as `kit`, the limiter off so channels add to the bit.
fn engine(active: &[usize], kit: bool) -> (Engine, ParamBank) {
    let mut e = Engine::new(SR, 64);
    for v in 0..VOICES {
        e.set_voice_source(v, tone(220.0 + 110.0 * v as f32));
        e.set_voice_steps(
            v,
            StepParams {
                on: false,
                ..transport()
            },
        );
        e.set_voice_active(v, active.contains(&v));
    }
    e.set_transport(&transport());
    e.standard_kit_lanes(0);
    set_kit(&mut e, kit);
    let arr = ParamBank::for_table(arrangement::params());
    arr.set_by_id("arrangement.amp.limit", 0.0);
    e.set_arrangement(&arr, false);
    let bank = ParamBank::new();
    bank.set_by_id("material.gain", 0.2);
    (e, bank)
}

fn set_kit(e: &mut Engine, on: bool) {
    e.set_kit(
        0,
        KitPattern::default(),
        KitParams {
            on,
            ..KitParams::default()
        },
    );
}

/// A strip's bank with `kinds` in its chain, each at `mix`.
fn strip(kinds: &[Kind], mix: f32) -> ParamBank {
    let bank = ParamBank::new();
    for &kind in kinds {
        let n = fx::add_to_chain(&bank, kind).unwrap();
        let id = fx::row_id(n, &format!("{}.mix", kind.name()));
        assert!(bank.set_by_id(&id, mix));
    }
    bank
}

/// Gives channel `c` a track with `bank`'s effects.
fn put(e: &mut Engine, c: usize, bank: &ParamBank) {
    e.set_strip(c, bank);
    e.set_strip_active(c, true);
}

/// `blocks` blocks, their left and right interleaved.
fn run(e: &mut Engine, bank: &ParamBank, blocks: usize) -> Vec<f32> {
    let mut all = Vec::with_capacity(blocks * BLOCK * 2);
    let mut out = [0.0; BLOCK * 2];
    for _ in 0..blocks {
        e.process_block(&mut out, bank);
        all.extend_from_slice(&out);
    }
    all
}

/// As `run`, returning what was tapped.
fn tapped(e: &mut Engine, bank: &ParamBank, blocks: usize) -> Vec<f32> {
    let mut all = Vec::with_capacity(blocks * BLOCK * 2);
    let mut out = [0.0; BLOCK * 2];
    for _ in 0..blocks {
        e.process_block(&mut out, bank);
        all.extend_from_slice(e.tapped());
    }
    all
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, s| m.max(s.abs()))
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|s| s.to_bits()).collect()
}

/// Voice 0 alone, through `strip`, played for half a second and then switched
/// out, as a voice parked to have its material swapped: from here only its
/// strip sounds.
fn a_tail(strip_bank: &ParamBank) -> (Engine, ParamBank) {
    let (mut e, bank) = engine(&[0], false);
    put(&mut e, 0, strip_bank);
    e.set_playing(true);
    run(&mut e, &bank, 94);
    e.set_voice_active(0, false);
    run(&mut e, &bank, 8);
    assert!(e.voice_idle(0));
    (e, bank)
}

#[test]
fn empty_strips_change_no_bit() {
    let busy = |strips: bool| {
        let (mut e, bank) = engine(&[0, 1, 2], true);
        let empty = ParamBank::new();
        e.set_voice_duck(
            1,
            Duck {
                key: Some(Key::Kit(0)),
                depth: 0.8,
                release_ms: 150.0,
                key_only: false,
            },
        );
        e.set_playing(true);
        let mut out = Vec::new();
        for part in 0..8 {
            if strips {
                for c in 0..CHANNELS {
                    e.set_strip(c, &empty);
                    e.set_strip_active(c, part % 3 != 2);
                    if part % 3 == 1 {
                        e.place_strip(c, &empty);
                    }
                }
            }
            match part {
                2 => e.set_voice_mix(2, MUTE),
                3 => e.set_kit_mix(0, MUTE),
                4 => {
                    e.set_voice_mix(2, Mix::default());
                    e.set_kit_mix(0, Mix::default());
                    e.set_voice_active(1, false);
                }
                5 => e.set_voice_active(1, true),
                6 => {
                    e.set_playing(false);
                    e.set_playing(true);
                }
                _ => {}
            }
            out.extend(run(&mut e, &bank, 100));
        }
        assert!((0..CHANNELS).all(|c| !e.strip_running(c)));
        out
    };
    let without = busy(false);
    assert!(peak(&without) > 0.1);
    assert_eq!(bits(&busy(true)), bits(&without));
}

#[test]
fn a_reverb_on_a_kit_leaves_the_voice_as_it_was() {
    let heard = |tap: Tap, reverb: bool| {
        let (mut e, bank) = engine(&[0], true);
        if reverb {
            put(&mut e, KIT, &strip(&[Kind::Reverb], 0.6));
        }
        e.set_tap(Some(tap));
        e.set_playing(true);
        tapped(&mut e, &bank, 200)
    };
    let voice = heard(Tap::Voice(0), false);
    assert!(peak(&voice) > 0.1);
    assert_eq!(bits(&heard(Tap::Voice(0), true)), bits(&voice));
    let dry = heard(Tap::Kit(0), false);
    let wet = heard(Tap::Kit(0), true);
    assert!(wet != dry, "the kit has its reverb");
    assert!(
        dry.chunks(2).all(|f| f[0] == f[1]),
        "a kit on its own is mono"
    );
    assert!(
        wet.chunks(2).any(|f| f[0] != f[1]),
        "and stereo after a reverb"
    );
}

#[test]
fn a_parked_voice_leaves_its_strip_ringing_and_a_mute_reaches_it() {
    let reverb = strip(&[Kind::Reverb], 1.0);
    let (mut e, bank) = a_tail(&reverb);
    assert!(peak(&run(&mut e, &bank, 20)) > 1e-3, "it rings");
    e.set_voice_mix(0, MUTE);
    // Past the bar line, two seconds on.
    run(&mut e, &bank, 400);
    assert_eq!(peak(&run(&mut e, &bank, 20)), 0.0, "muted, tail and all");
    assert!(e.strip_running(0), "running behind the mute");
}

#[test]
fn a_dip_reaches_the_tail() {
    let render = |depth: f32| {
        let (mut e, bank) = a_tail(&strip(&[Kind::Reverb], 1.0));
        e.set_voice_duck(
            0,
            Duck {
                key: Some(Key::Kit(0)),
                depth,
                release_ms: 200.0,
                key_only: false,
            },
        );
        // The kit keys and is not itself heard.
        e.set_kit_gain(0, 0.0);
        set_kit(&mut e, true);
        run(&mut e, &bank, 200)
    };
    let (flat, dipped) = (render(0.0), render(1.0));
    let lowest = flat
        .chunks(512)
        .zip(dipped.chunks(512))
        .filter(|(a, _)| peak(a) > 1e-3)
        .map(|(a, b)| peak(b) / peak(a))
        .fold(1.0f32, f32::min);
    assert!(lowest < 0.3, "the tail was never dipped: {lowest}");
}

#[test]
fn a_seek_leaves_the_tail_ringing() {
    let (mut e, bank) = a_tail(&strip(&[Kind::Reverb], 1.0));
    e.seek(64);
    run(&mut e, &bank, 400);
    assert!(peak(&run(&mut e, &bank, 1)) > 1e-5);
}

#[test]
fn stop_then_play_starts_silent() {
    let fx = strip(&[Kind::Delay, Kind::Reverb], 1.0);
    let (mut e, bank) = a_tail(&fx);
    assert!(peak(&run(&mut e, &bank, 10)) > 1e-3);
    e.set_playing(false);
    assert_eq!(peak(&run(&mut e, &bank, 4)), 0.0);
    e.set_playing(true);
    let out = run(&mut e, &bank, 400);
    // The limiter still holds its look-ahead from before the stop, strips or
    // none.
    assert_eq!(peak(&out[2 * e.latency()..]), 0.0);
}

#[test]
fn a_new_track_on_a_channel_hears_nothing_of_the_last_one() {
    let (mut e, bank) = a_tail(&strip(&[Kind::Delay, Kind::Reverb], 1.0));
    let before = run(&mut e, &bank, 4);
    assert!(peak(&before) > 1e-3);
    // The same effects, so nothing but the forgetting tells them apart.
    e.place_strip(0, &strip(&[Kind::Delay, Kind::Reverb], 1.0));
    // Two blocks: the 5 ms fade, and the limiter's look-ahead.
    let fading = run(&mut e, &bank, 2);
    assert!(peak(&fading[..128]) > 0.0, "faded, not cut");
    assert_eq!(peak(&run(&mut e, &bank, 400)), 0.0);

    // Onto a channel with no effects: the old ones go the same way and the
    // channel is left alone.
    let (mut e, bank) = a_tail(&strip(&[Kind::Delay], 1.0));
    e.place_strip(0, &ParamBank::new());
    run(&mut e, &bank, 2);
    assert_eq!(peak(&run(&mut e, &bank, 200)), 0.0);
    assert!(!e.strip_running(0));
}

#[test]
fn a_removed_melody_tracks_tail_fades_with_it() {
    let (mut e, bank) = engine(&[0], false);
    put(&mut e, 0, &strip(&[Kind::Reverb], 1.0));
    e.set_playing(true);
    run(&mut e, &bank, 94);
    e.set_voice_active(0, false);
    e.set_strip_active(0, false);
    // Three blocks: the 10 ms fade, and the limiter's look-ahead.
    let fade = run(&mut e, &bank, 3);
    assert!(peak(&fade[..256]) > 1e-3, "faded, not cut");
    assert_eq!(peak(&run(&mut e, &bank, 100)), 0.0);
    assert!(!e.strip_running(0));
}

#[test]
fn a_removed_drums_track_rings_out_through_its_effects() {
    let delay = strip(&[Kind::Delay], 1.0);
    let n = fx::order_of(&delay).as_slice()[0] as usize;
    // Longer than the quiet the song's end waits for.
    assert!(delay.set_by_id(&fx::row_id(n, "delay.time"), 600.0));
    assert!(delay.set_by_id(&fx::row_id(n, "delay.feedback"), 0.6));
    let (mut e, bank) = engine(&[], true);
    put(&mut e, KIT, &delay);
    e.set_playing(true);
    run(&mut e, &bank, 100);
    e.set_kit_active(0, false);
    e.set_strip_active(KIT, false);
    let out = run(&mut e, &bank, 1_700);
    // Repeats well after the hits, 600 ms apart.
    let late = (2 * SR as usize * 2)..(3 * SR as usize * 2);
    assert!(peak(&out[late]) > 1e-3, "the echoes go on");
    assert!(!e.strip_running(KIT), "and end");
    assert_eq!(peak(&out[out.len() - 2_000..]), 0.0);
}

#[test]
fn a_ring_that_will_not_die_is_ended_after_eight_seconds() {
    let delay = strip(&[Kind::Delay], 1.0);
    let n = fx::order_of(&delay).as_slice()[0] as usize;
    assert!(delay.set_by_id(&fx::row_id(n, "delay.feedback"), 1.0));
    let (mut e, bank) = engine(&[], true);
    put(&mut e, KIT, &delay);
    e.set_playing(true);
    run(&mut e, &bank, 100);
    e.set_kit_active(0, false);
    e.set_strip_active(KIT, false);
    let seconds = |s: f32| (s * SR) as usize / BLOCK;
    run(&mut e, &bank, seconds(7.9));
    assert!(e.strip_running(KIT));
    run(&mut e, &bank, seconds(0.3));
    assert!(!e.strip_running(KIT));
}

#[test]
fn a_fader_does_not_snap_under_a_ringing_strip() {
    let (mut e, bank) = a_tail(&strip(&[Kind::Reverb], 1.0));
    let before = run(&mut e, &bank, 1);
    // Woken with its fader somewhere else.
    e.set_voice_gain(0, 0.0);
    e.set_voice_active(0, true);
    let after = run(&mut e, &bank, 1);
    assert!(peak(&before) > 1e-3);
    assert!(
        peak(&after[..32]) > peak(&before) * 0.25,
        "the tail was cut to the new fader"
    );
}

#[test]
fn one_channel_starts_its_effects_in_a_block() {
    let driven = |waits: usize| {
        let (mut e, bank) = engine(&[0, 1, 2], false);
        let drive = strip(&[Kind::Drive], 1.0);
        for c in 0..3 {
            put(&mut e, c, &drive);
        }
        // Blocks while stopped, in which effects can be started.
        run(&mut e, &bank, waits);
        e.set_tap(Some(Tap::Voice(2)));
        e.set_playing(true);
        tapped(&mut e, &bank, 3)
    };
    let dry = {
        let (mut e, bank) = engine(&[0, 1, 2], false);
        e.set_tap(Some(Tap::Voice(2)));
        e.set_playing(true);
        tapped(&mut e, &bank, 3)
    };
    let block = BLOCK * 2;
    let waited = driven(0);
    assert_eq!(peak(&waited[..2 * block]), 0.0, "silent while it waits");
    assert!(peak(&waited[2 * block..]) > 0.0, "the third's turn");
    assert!(waited[2 * block..] != dry[2 * block..]);
    // Stopped long enough, all three are ready at Play.
    assert!(driven(3)[..block] != dry[..block]);
}

#[test]
fn two_strips_do_not_wear_together() {
    let (mut e, bank) = engine(&[0, 1], false);
    for v in 0..2 {
        e.set_voice_source(v, tone(220.0));
    }
    let wear = strip(&[Kind::Wear], 1.0);
    let n = fx::order_of(&wear).as_slice()[0] as usize;
    for row in ["wear.unstable", "wear.dropouts"] {
        assert!(wear.set_by_id(&fx::row_id(n, row), 1.0));
    }
    put(&mut e, 0, &wear);
    put(&mut e, 1, &wear);
    run(&mut e, &bank, 4);
    let mut of = |v: usize| {
        e.set_playing(false);
        run(&mut e, &bank, 4);
        e.set_tap(Some(Tap::Voice(v)));
        e.set_playing(true);
        tapped(&mut e, &bank, 400)
    };
    assert!(of(0) != of(1));
}

/// A delay wholly wet, so anything heard before its first repeat came
/// through dry.
fn wet_delay() -> ParamBank {
    let bank = strip(&[Kind::Delay], 1.0);
    let n = fx::order_of(&bank).as_slice()[0] as usize;
    assert!(bank.set_by_id(&fx::row_id(n, "delay.time"), 500.0));
    bank
}

/// Every channel sounding, with a wet delay on each when `put_on`.
fn twelve(put_on: bool) -> (Engine, ParamBank) {
    let (mut e, bank) = engine(&(0..VOICES).collect::<Vec<_>>(), true);
    for k in 0..CHANNELS - VOICES {
        e.standard_kit_lanes(k);
        e.set_kit(k, KitPattern::default(), KitParams::default());
        e.set_kit_active(k, true);
    }
    if put_on {
        let wet = wet_delay();
        for c in 0..CHANNELS {
            put(&mut e, c, &wet);
        }
    }
    (e, bank)
}

fn tap_of(c: usize) -> Tap {
    if c < VOICES {
        Tap::Voice(c)
    } else {
        Tap::Kit(c - VOICES)
    }
}

/// Under the delay's first repeat: 400 ms of blocks.
const BEFORE_REPEAT: usize = 75;

#[test]
fn play_is_never_dry_however_soon_it_comes() {
    for c in 0..CHANNELS {
        // Prepared for one, some and all channels before Play, then again
        // after a Stop.
        for stopped in [0, 3, CHANNELS] {
            let (mut e, bank) = twelve(true);
            e.set_tap(Some(tap_of(c)));
            for again in [false, true] {
                run(&mut e, &bank, stopped);
                e.set_playing(true);
                let first = tapped(&mut e, &bank, BEFORE_REPEAT);
                assert_eq!(peak(&first), 0.0, "channel {c}, {stopped} stopped, {again}");
                run(&mut e, &bank, 40);
                e.set_playing(false);
            }
        }
    }
}

#[test]
fn effects_arriving_while_playing_fade_the_channel_out_and_stay_wet() {
    // Kits are silent with no hits, so only the voices say anything here.
    for c in 0..VOICES {
        let (mut e, bank) = twelve(false);
        e.set_tap(Some(tap_of(c)));
        e.set_playing(true);
        assert!(peak(&tapped(&mut e, &bank, 100)) > 0.1);
        let wet = wet_delay();
        for c in 0..CHANNELS {
            e.place_strip(c, &wet);
            e.set_strip_active(c, true);
        }
        let after = tapped(&mut e, &bank, BEFORE_REPEAT);
        // `DUCK_MS` out, and silent from there.
        let out = (SR * 0.006) as usize * 2;
        assert_eq!(peak(&after[out..]), 0.0, "channel {c}");
        let step = after
            .chunks(2)
            .zip(after.chunks(2).skip(1))
            .fold(0.0f32, |m, (a, b)| m.max((a[0] - b[0]).abs()));
        assert!(step < 0.05, "channel {c} stepped by {step}");
    }
}

#[test]
fn the_song_waits_out_a_tracks_long_echo() {
    // A note, its repeats 900 ms apart and a song of one bar, two seconds: after the
    // song's end the repeats are further apart than the engine's own quiet,
    // which would stop the transport between two of them.
    let (mut e, bank) = engine(&[0], false);
    let delay = strip(&[Kind::Delay], 1.0);
    let n = fx::order_of(&delay).as_slice()[0] as usize;
    assert!(delay.set_by_id(&fx::row_id(n, "delay.time"), 900.0));
    put(&mut e, 0, &delay);
    e.set_alone(Alone::Song);
    e.set_song_end(Some(16));
    e.set_playing(true);
    // The voice is parked before the song ends.
    run(&mut e, &bank, 40);
    e.set_voice_active(0, false);
    // To 2.56 s: past the end by more than the engine's own quiet.
    run(&mut e, &bank, 440);
    assert!(e.playing(), "stopped between two repeats");
}

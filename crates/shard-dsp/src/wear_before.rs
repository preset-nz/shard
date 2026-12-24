//! Wear as it was before Speed and Snag (main at a494d3e), frozen. Only the
//! tests build it: at those rows' defaults the node must match it sample for
//! sample. A copy rather than a stored render, because `sin`, `exp` and
//! `powf` differ in their last bit between platforms. When Wear's sound at the
//! defaults is meant to change, delete this file and its test.

#![allow(dead_code)]

use crate::rng::Rng;
use crate::smooth::OnePole;
use core::f32::consts::TAU;

/// Where the read point sits, in milliseconds, before any modulation. This is
/// also the wet signal's latency. More than the widest excursion, with a
/// little to spare.
const CENTRE_MS: f32 = 14.0;
/// The line's length, in milliseconds. The read point never gets near the end.
const LINE_MS: f32 = 40.0;
/// Wow's sine rate, in hertz.
const WOW_HZ: f32 = 0.4;
/// Wow's sine reach at full, in milliseconds either way.
const WOW_MS: f32 = 6.0;
/// Wow's random walk reach at full, in milliseconds either way.
const WALK_MS: f32 = 2.0;
/// How far the right side's wow is behind the left's, in turns.
const WOW_PHASE_R: f32 = 1.0 / 12.0;
/// Flutter's centre rate, in hertz. It wanders a fifth either way.
const FLUTTER_HZ: f32 = 7.5;
/// Flutter's reach at full, in milliseconds either way.
const FLUTTER_MS: f32 = 0.12;
/// Unstable's reach at full, in milliseconds either way.
const UNSTABLE_MS: f32 = 4.5;
/// Most the pitch leaves true by, in cents, with unstable at full on its own.
const UNSTABLE_CENTS: f32 = 50.0;
/// Most the pitch leaves true by, in cents, with wow at full on its own.
const WOW_CENTS: f32 = 40.0;
/// Most the pitch leaves true by, in cents, with flutter at full on its own.
const FLUTTER_CENTS: f32 = 20.0;
/// Most the pitch leaves true by, in cents, with every source at full.
const MAX_CENTS: f32 = 115.0;
/// The low-pass gate's cutoff when fully open, in hertz.
const DULL_TOP_HZ: f32 = 12_000.0;
/// And at its dullest, in hertz.
const DULL_BOTTOM_HZ: f32 = 900.0;
/// The envelope follower's rise and fall, in milliseconds.
const ENV_ATTACK_MS: f32 = 5.0;
const ENV_RELEASE_MS: f32 = 120.0;
/// How much of the dulled range a loud input opens, 0 to 1 in the exponent.
const OPENS: f32 = 0.75;
/// The envelope level at which the gate is fully open.
const LOUD: f32 = 0.3;
/// Dropouts a second per side at full.
const DROPOUT_RATE_HZ: f32 = 6.0;
/// The shortest and longest dropout, in milliseconds.
const DROPOUT_MIN_MS: f32 = 5.0;
const DROPOUT_MAX_MS: f32 = 60.0;
/// Chance a dropout dulls instead of dipping.
const DULL_SHARE: f32 = 0.4;
/// How often the chaotic system is stepped, in hertz.
const CHAOS_HZ: f32 = 100.0;
/// The Lorenz system's x coordinate stays inside about this.
const LORENZ_SCALE: f32 = 20.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct WearParams {
    /// Slow pitch sway, 0 to 1.
    pub(super) wow: f32,
    /// Fast pitch shiver, 0 to 1.
    pub(super) flutter: f32,
    /// Chaotic pitch lurching, 0 to 1. Up to roughly 50 cents.
    pub(super) unstable: f32,
    /// How many dropouts, and how deep, 0 to 1.
    pub(super) dropouts: f32,
    /// How far the low-pass gate closes, 0 to 1.
    pub(super) dull: f32,
    /// Dry to wet, 0 to 1.
    pub(super) mix: f32,
}

impl Default for WearParams {
    fn default() -> Self {
        Self {
            wow: 0.4,
            flutter: 0.3,
            unstable: 0.0,
            dropouts: 0.2,
            dull: 0.4,
            mix: 0.7,
        }
    }
}

/// A slow random path: a new target now and then, through two poles, so it
/// never turns a corner. Bounded to plus or minus one.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wander {
    target: f32,
    a: OnePole,
    b: OnePole,
    count: u32,
    period: u32,
}

impl Wander {
    /// A new target every `period_ms`, smoothed by `smooth_ms` twice.
    pub(super) fn new(period_ms: f32, smooth_ms: f32, sample_rate: f32) -> Self {
        let pole = || {
            let mut p = OnePole::new();
            p.set_time(smooth_ms, sample_rate);
            p
        };
        Self {
            target: 0.0,
            a: pole(),
            b: pole(),
            count: 0,
            period: (period_ms * 0.001 * sample_rate).max(1.0) as u32,
        }
    }

    /// `gain` makes up for the smoothing taking the swing out of it.
    #[inline]
    pub(super) fn process(&mut self, rng: &mut Rng, gain: f32) -> f32 {
        if self.count == 0 {
            self.target = rng.next_bipolar();
            self.count = self.period;
        }
        self.count -= 1;
        (self.b.process(self.a.process(self.target)) * gain).clamp(-1.0, 1.0)
    }
}

/// Everything a side keeps to itself: flutter, the chaotic system, the
/// dropouts and the low-pass gate.
struct Side {
    rng: Rng,
    flutter_phase: f32,
    flutter_rate: Wander,
    flutter_size: Wander,
    lorenz: [f32; 3],
    chaos_count: u32,
    chaos_a: OnePole,
    chaos_b: OnePole,
    chaos_now: f32,
    /// Samples left in the dropout under way, or zero.
    drop_left: u32,
    drop_gain_target: f32,
    drop_dull_target: f32,
    drop_gain: OnePole,
    drop_dull: OnePole,
    env: f32,
    lp: [f32; 2],
}

impl Side {
    fn new(seed: u32, sample_rate: f32) -> Self {
        let mut rng = Rng::new(seed);
        let smoother = |ms: f32, v: f32| {
            let mut p = OnePole::new();
            p.set_time(ms, sample_rate);
            p.reset(v);
            p
        };
        // A different starting point for each side, near the attractor.
        let mut lorenz = [
            1.0 + rng.next_bipolar(),
            1.0 + rng.next_bipolar(),
            20.0 + rng.next_bipolar(),
        ];
        for _ in 0..400 {
            lorenz_step(&mut lorenz);
        }
        let flutter_phase = rng.next_f32();
        Self {
            rng,
            flutter_phase,
            flutter_rate: Wander::new(40.0, 60.0, sample_rate),
            flutter_size: Wander::new(60.0, 80.0, sample_rate),
            lorenz,
            chaos_count: 0,
            chaos_a: smoother(40.0, 0.0),
            chaos_b: smoother(40.0, 0.0),
            chaos_now: 0.0,
            drop_left: 0,
            drop_gain_target: 1.0,
            drop_dull_target: 0.0,
            drop_gain: smoother(3.0, 1.0),
            drop_dull: smoother(8.0, 0.0),
            env: 0.0,
            lp: [0.0; 2],
        }
    }

    /// Forgets the audio the side holds: the envelope, the gate's filter and
    /// any dropout under way. The chaotic system and flutter carry on.
    fn reset(&mut self) {
        self.env = 0.0;
        self.lp = [0.0; 2];
        self.drop_left = 0;
        self.drop_gain_target = 1.0;
        self.drop_dull_target = 0.0;
        self.drop_gain.reset(1.0);
        self.drop_dull.reset(0.0);
    }

    /// This sample's flutter and chaos, each in plus or minus one.
    #[inline]
    fn modulate(&mut self, sample_rate: f32, chaos_period: u32) -> (f32, f32) {
        let jitter = self.flutter_rate.process(&mut self.rng, 3.0);
        let size = self.flutter_size.process(&mut self.rng, 3.0);
        self.flutter_phase += FLUTTER_HZ * (1.0 + 0.2 * jitter) / sample_rate;
        self.flutter_phase -= self.flutter_phase.floor();
        let flutter = (TAU * self.flutter_phase).sin() * (0.75 + 0.25 * size);

        if self.chaos_count == 0 {
            lorenz_step(&mut self.lorenz);
            let x = self.lorenz[0];
            if !x.is_finite() || x.abs() > 100.0 {
                // Cannot happen with these constants; a guard, not a path.
                self.lorenz = [1.0, 1.0, 20.0];
            }
            self.chaos_now = (self.lorenz[0] / LORENZ_SCALE).clamp(-1.0, 1.0);
            self.chaos_count = chaos_period;
        }
        self.chaos_count -= 1;
        let chaos = self.chaos_b.process(self.chaos_a.process(self.chaos_now));
        (flutter, chaos)
    }

    /// Run the dropout scheduler one sample and give back the level to
    /// multiply by (1 is untouched) and how far to close the low-pass gate
    /// (0 is not at all).
    #[inline]
    fn dropout(&mut self, amount: f32, sample_rate: f32) -> (f32, f32) {
        if self.drop_left > 0 {
            self.drop_left -= 1;
            if self.drop_left == 0 {
                self.drop_gain_target = 1.0;
                self.drop_dull_target = 0.0;
            }
        } else if amount > 0.0 && self.rng.next_f32() < amount * DROPOUT_RATE_HZ / sample_rate {
            let ms = DROPOUT_MIN_MS + self.rng.next_f32() * (DROPOUT_MAX_MS - DROPOUT_MIN_MS);
            self.drop_left = (ms * 0.001 * sample_rate) as u32;
            let depth = (0.3 + 0.7 * amount) * (0.4 + 0.6 * self.rng.next_f32());
            if self.rng.next_f32() < DULL_SHARE {
                self.drop_dull_target = (0.5 + 0.5 * amount).min(1.0);
            } else {
                self.drop_gain_target = 1.0 - depth.min(1.0);
            }
        }
        (
            self.drop_gain.process(self.drop_gain_target),
            self.drop_dull.process(self.drop_dull_target),
        )
    }
}

/// One step of the Lorenz system, in two Euler halves. Time runs 0.008
/// units a step, so with 100 steps a second one loop of its spiral takes
/// about a second.
#[inline]
fn lorenz_step(s: &mut [f32; 3]) {
    const DT: f32 = 0.004;
    for _ in 0..2 {
        let [x, y, z] = *s;
        s[0] = x + DT * 10.0 * (y - x);
        s[1] = y + DT * (x * (28.0 - z) - y);
        s[2] = z + DT * (x * y - 8.0 / 3.0 * z);
    }
}

pub(super) struct Wear {
    /// Interleaved stereo frames, sized once. `write` is the newest.
    line: Vec<f32>,
    write: usize,
    frames: usize,
    sample_rate: f32,
    chaos_period: u32,
    wow_phase: f32,
    walk: Wander,
    walk_rng: Rng,
    sides: [Side; 2],
    wow: OnePole,
    flutter: OnePole,
    unstable: OnePole,
    mix: OnePole,
    attack: f32,
    release: f32,
}

impl Wear {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self::seeded(sample_rate, 0)
    }

    /// Seeded with `salt` mixed in (`rng::salt`); zero is `new`.
    pub(super) fn seeded(sample_rate: f32, salt: u32) -> Self {
        Self::with_seed(sample_rate, 0x5EED_0001 ^ salt)
    }

    /// Every random source is derived from `seed`, so equal seeds render
    /// equal sound.
    pub(super) fn with_seed(sample_rate: f32, seed: u32) -> Self {
        let frames = (LINE_MS * 0.001 * sample_rate).ceil() as usize + 4;
        let d = WearParams::default();
        // Depths move a read point by milliseconds, so a step in one is a
        // glide in pitch. Slow, to keep that glide to a few tens of cents.
        let smoother = |ms: f32, v: f32| {
            let mut p = OnePole::new();
            p.set_time(ms, sample_rate);
            p.reset(v);
            p
        };
        let coef = |ms: f32| 1.0 - (-1.0 / (ms * 0.001 * sample_rate)).exp();
        Self {
            line: vec![0.0; frames * 2],
            write: 0,
            frames,
            sample_rate,
            chaos_period: (sample_rate / CHAOS_HZ).max(1.0) as u32,
            wow_phase: 0.0,
            walk: Wander::new(50.0, 400.0, sample_rate),
            walk_rng: Rng::new(seed ^ 0xA5A5_1234),
            sides: [
                Side::new(seed.wrapping_mul(0x9E37_79B1) ^ 0x1111_1111, sample_rate),
                Side::new(seed.wrapping_mul(0x85EB_CA6B) ^ 0x2222_2222, sample_rate),
            ],
            wow: smoother(200.0, d.wow),
            flutter: smoother(200.0, d.flutter),
            unstable: smoother(200.0, d.unstable),
            mix: smoother(20.0, 0.0),
            attack: coef(ENV_ATTACK_MS),
            release: coef(ENV_RELEASE_MS),
        }
    }

    /// Four-point interpolated read, `delay` samples back.
    #[inline]
    fn tap(&self, ch: usize, delay: f32) -> f32 {
        let d = delay.clamp(2.0, (self.frames - 3) as f32);
        let whole = d.floor();
        let t = d - whole;
        let n = self.frames;
        let at = |back: usize| self.line[((self.write + n - back) % n) * 2 + ch];
        let w = whole as usize;
        let (xm1, x0, x1, x2) = (at(w - 1), at(w), at(w + 1), at(w + 2));
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * t + c2) * t + c1) * t + x0
    }

    /// Forgets all audio held in the delay line, the gate and the envelope,
    /// and ends any dropout under way. The drift and the seed carry on.
    pub(super) fn reset(&mut self) {
        self.line.fill(0.0);
        for side in self.sides.iter_mut() {
            side.reset();
        }
    }

    #[inline]
    pub(super) fn process(&mut self, l: f32, r: f32, p: &WearParams) -> (f32, f32) {
        let wow = self.wow.process(p.wow.clamp(0.0, 1.0));
        let flutter = self.flutter.process(p.flutter.clamp(0.0, 1.0));
        let unstable = self.unstable.process(p.unstable.clamp(0.0, 1.0));
        let dull = p.dull.clamp(0.0, 1.0);
        let dropouts = p.dropouts.clamp(0.0, 1.0);
        let mix = self.mix.process(p.mix.clamp(0.0, 1.0));
        // Snap the last of a fade to a true zero, as the chorus does.
        let mix = if p.mix <= 0.0 && mix < 1e-5 {
            self.mix.reset(0.0);
            0.0
        } else {
            mix
        };

        self.write = (self.write + 1) % self.frames;
        self.line[self.write * 2] = l;
        self.line[self.write * 2 + 1] = r;

        self.wow_phase += WOW_HZ / self.sample_rate;
        self.wow_phase -= self.wow_phase.floor();
        let walk = self.walk.process(&mut self.walk_rng, 2.5);

        let ms_to_samples = 0.001 * self.sample_rate;
        let inputs = [l, r];
        let mut out = [0.0; 2];
        for ch in 0..2 {
            let phase = self.wow_phase - WOW_PHASE_R * ch as f32;
            let wow_ms = wow * (WOW_MS * (TAU * phase).sin() + WALK_MS * walk);
            let (fl, chaos) = self.sides[ch].modulate(self.sample_rate, self.chaos_period);
            let ms =
                CENTRE_MS + wow_ms + flutter * FLUTTER_MS * fl + unstable * UNSTABLE_MS * chaos;
            let delayed = self.tap(ch, ms * ms_to_samples);

            let side = &mut self.sides[ch];
            let (gain, dulling) = side.dropout(dropouts, self.sample_rate);

            // The follower reads the input, before the delay, so the gate
            // opens as the note arrives rather than 14 ms after.
            let x = inputs[ch].abs();
            let k = if x > side.env {
                self.attack
            } else {
                self.release
            };
            side.env += k * (x - side.env);
            if side.env < 1e-12 {
                side.env = 0.0;
            }
            let open = (side.env / LOUD).min(1.0);
            let closed = dull * (1.0 - OPENS * open);
            let mut cutoff = DULL_TOP_HZ * (DULL_BOTTOM_HZ / DULL_TOP_HZ).powf(closed);
            cutoff *= 1.0 - 0.75 * dulling;
            let g = 1.0 - (-TAU * cutoff / self.sample_rate).exp();
            for s in side.lp.iter_mut() {
                // Flush the tail before it reaches denormals.
                if s.abs() < 1e-20 {
                    *s = 0.0;
                }
            }
            side.lp[0] += g * (delayed - side.lp[0]);
            side.lp[1] += g * (side.lp[0] - side.lp[1]);
            let wet = side.lp[1] * gain;

            out[ch] = inputs[ch] * (1.0 - mix) + wet * mix;
        }
        if mix == 0.0 {
            return (l, r);
        }
        (out[0], out[1])
    }
}

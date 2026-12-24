//! Radio.
//!
//! The incoming sound is a station somewhere on a dial. Off the station there
//! is static and a whistle; turn towards it and the tune comes through in
//! parts, some of it clear while the rest still hisses; then it locks in.
//!
//! The parts are [`BANDS`] frequency bands, and each comes in at its own point
//! around the station. Distance from the station is counted in station widths:
//! the dial's distance from the middle over the reach that Width sets. A band
//! holds its signal up to its own point, then turns to noise over the next
//! [`BAND_FADE`] of the reach. The points are dealt out to the bands from the
//! seed, once for each side of the station, so arriving from the left sounds
//! unlike arriving from the right. At the station every band is signal; a
//! whole reach away none is, and nothing of the input is left.
//!
//! A band crosses at constant power, signal times a sine and noise times the
//! cosine. The noise is each band's own: a white source a band, cut to the
//! band, and set to the level of what the input has in that band (followed
//! over [`FOLLOW_MS`]), with a share of the whole input's level in a fixed
//! radio colour so that a band the input leaves empty still hisses. It never
//! falls under [`FLOOR_RMS`], so there is static over silence, as on a radio.
//! Each band's hiss wavers a little on its own, and there is the odd crackle.
//! Static sets how loud all of it is; at [`STATIC_UNITY`] it is as loud as the
//! sound it replaces. The static is the same on both sides.
//!
//! The whistle is one sine whose pitch is the distance from the station,
//! [`WHISTLE_MAX_HZ`] at the end of the dial, sliding through zero in the
//! middle. It is silent once the station is locked.
//!
//! Drift adds a slow random walk to the dial, up to [`DRIFT_REACH`] of it
//! either way, so a good setting does not stay good.
//!
//! Speaker closes a high-pass and a low-pass (`filter.rs`, 24 dB an octave)
//! around the middle of the range, over signal, static and whistle alike.
//!
//! **The split** is a chain of eighth-order Linkwitz-Riley crossovers, 48 dB
//! an octave, built from `bands.rs`'s sections. Steep, so that a band turned
//! to noise between two clear ones is really gone: at half the slope its
//! neighbours would still carry it at a third of its level. The bands already taken off go through the all-pass of each
//! later crossover, so with every band at full they sum to an all-pass: flat
//! in level, turned in phase. A partial Mix therefore blends against the input
//! run through that same all-pass, or the two would comb; over the first
//! [`ALIGN_MIX`] of Mix the dry side moves from the input to it.
//!
//! At zero mix the node is a bit-exact bypass, and everything keeps running
//! underneath. Every random source is seeded, so a render is the same every
//! time.

use crate::bands::{Biquad, Coef, Cut};
use crate::filter::{Filter, FilterParams, FilterSlope, FilterType};
use crate::rng::Rng;
use crate::smooth::OnePole;
use crate::wear::Wander;
use core::f32::consts::{FRAC_PI_2, TAU};

/// How many bands the sound is split into.
pub const BANDS: usize = 8;
/// Where one band meets the next, in hertz.
pub const CROSSOVERS_HZ: [f32; BANDS - 1] = [150.0, 300.0, 550.0, 1000.0, 1800.0, 3200.0, 6000.0];
/// How far from the middle of the dial the last band is gone, at Width 0 and
/// at Width 1. The dial runs from -1 to 1.
pub const REACH_MIN: f32 = 0.06;
pub const REACH_MAX: f32 = 0.78;
/// The first band's point, and the step to each next one, in reaches.
const LAG_FIRST: f32 = 0.08;
const LAG_STEP: f32 = 0.1;
/// How far a point is moved off that grid, either way.
const LAG_JITTER: f32 = 0.02;
/// How long a band takes to turn from signal to noise, in reaches.
pub const BAND_FADE: f32 = 0.2;
/// The furthest Drift takes the station, in dial.
pub const DRIFT_REACH: f32 = 0.2;
/// The whistle's pitch at the end of the dial, in hertz.
pub const WHISTLE_MAX_HZ: f32 = 4000.0;
/// The whistle's peak at full, against the input's RMS.
const WHISTLE_LEVEL: f32 = 0.9;
/// The Static setting at which the noise is as loud as the input.
pub const STATIC_UNITY: f32 = 0.6;
/// The quietest the static's reference goes: -32 dBFS.
pub const FLOOR_RMS: f32 = 0.025;
/// The loudest the reference goes, so that static and whistle over a full
/// scale input stay in range: -10 dBFS.
pub const CEILING_RMS: f32 = 0.3;
/// How the static's level is followed, as a time constant.
pub const FOLLOW_MS: f32 = 200.0;
/// How much of a band's static follows that band; the rest follows the whole
/// input, in the colour below.
const OWN_SHARE: f32 = 0.8;
/// The static's colour: each band's share of its power. Sums to one.
const COLOUR: [f32; BANDS] = [0.04, 0.08, 0.13, 0.17, 0.21, 0.19, 0.12, 0.06];
/// The bottom of the lowest band's static, so it never rumbles at DC.
const NOISE_LOW_HZ: f32 = 40.0;
/// Crackles a second, their height and how fast they die.
const CRACKLE_HZ: f32 = 8.0;
const CRACKLE_PEAK: f32 = 2.0;
const CRACKLE_MS: f32 = 1.5;
/// How much a band's hiss wavers.
const WAVER: f32 = 0.3;
/// The small speaker's corners at full, in hertz.
pub const SPEAKER_LOW_HZ: f32 = 400.0;
pub const SPEAKER_HIGH_HZ: f32 = 3000.0;
/// The share of Speaker over which the filters are blended in, so that zero is
/// the full range.
const SPEAKER_BLEND: f32 = 0.1;
/// The share of Mix over which the dry side takes on the split's phase.
pub const ALIGN_MIX: f32 = 0.05;
/// The damping of the two sections of a fourth-order Butterworth filter.
const BUTTERWORTH_Q: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_376_5];
/// Crossovers are kept below this share of the sample rate.
const NYQUIST_SHARE: f32 = 0.45;
/// Each of the two poles that smooth the dial and the width.
const DIAL_MS: f32 = 20.0;

#[derive(Debug, Clone, Copy)]
pub struct RadioParams {
    /// Where the dial is, -1 to 1. Zero is on the station.
    pub dial: f32,
    /// How much of the dial the station covers, 0 to 1.
    pub width: f32,
    /// How loud the noise is, 0 to 1.
    pub static_level: f32,
    /// How loud the whistle is, 0 to 1.
    pub whistle: f32,
    /// How far the station wanders, 0 to 1.
    pub drift: f32,
    /// Full range to a small speaker, 0 to 1.
    pub speaker: f32,
    /// Dry to wet, 0 to 1.
    pub mix: f32,
}

impl Default for RadioParams {
    fn default() -> Self {
        Self {
            dial: 0.0,
            width: 0.4,
            static_level: 0.6,
            whistle: 0.25,
            drift: 0.15,
            speaker: 0.5,
            mix: 0.0,
        }
    }
}

#[inline]
fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The dial distance at which the last band is gone.
pub fn reach(width: f32) -> f32 {
    REACH_MIN + (REACH_MAX - REACH_MIN) * width.clamp(0.0, 1.0)
}

/// Where each band gives way, in reaches, for each side of the station. The
/// two sides are dealt apart: on average a band's place in the queue differs
/// by at least two and a half between them.
fn deal(rng: &mut Rng) -> [[f32; BANDS]; 2] {
    fn shuffled(rng: &mut Rng) -> [usize; BANDS] {
        let mut a: [usize; BANDS] = core::array::from_fn(|i| i);
        for i in (1..BANDS).rev() {
            a.swap(i, rng.next_u32() as usize % (i + 1));
        }
        a
    }
    let left = shuffled(rng);
    // The mirror image is as far apart as two deals get, and is what is left
    // if no shuffle is far enough.
    let mut right = left.map(|p| BANDS - 1 - p);
    for _ in 0..64 {
        let next = shuffled(rng);
        let apart: usize = left.iter().zip(next).map(|(a, b)| a.abs_diff(b)).sum();
        if apart >= 20 {
            right = next;
            break;
        }
    }
    [left, right].map(|side| {
        side.map(|place| LAG_FIRST + LAG_STEP * place as f32 + LAG_JITTER * rng.next_bipolar())
    })
}

/// One crossover: a fourth-order Butterworth pair's two sections.
type Cuts = [Cut; 2];

fn cuts(freq: f32, sample_rate: f32) -> Cuts {
    BUTTERWORTH_Q.map(|q| Cut::with_q(freq, sample_rate, q))
}

/// The filter run twice over, which makes it eighth order.
#[inline]
fn steep(state: &mut [Biquad; 4], x: f64, a: &Coef, b: &Coef) -> f64 {
    let y = state[0].process(x, a);
    let y = state[1].process(y, b);
    let y = state[2].process(y, a);
    state[3].process(y, b)
}

/// One crossover's memory, below and above.
#[derive(Debug, Clone, Copy, Default)]
struct Lr8 {
    lp: [Biquad; 4],
    hp: [Biquad; 4],
}

impl Lr8 {
    #[inline]
    fn split(&mut self, x: f64, c: &Cuts) -> (f64, f64) {
        (
            steep(&mut self.lp, x, &c[0].lp, &c[1].lp),
            steep(&mut self.hp, x, &c[0].hp, &c[1].hp),
        )
    }
}

/// One side's split, and the all-passes that keep the bands in step.
#[derive(Debug, Clone, Copy, Default)]
struct Split {
    cuts: [Lr8; BANDS - 1],
    /// For the input summed back untouched, and for the received signal.
    dry: [[Biquad; 2]; BANDS - 2],
    wet: [[Biquad; 2]; BANDS - 2],
}

impl Split {
    /// `x` split and summed back twice: with every band at full, and with each
    /// band at its `gain`. Adds each band's power to `power`.
    #[inline]
    fn process(
        &mut self,
        x: f64,
        cuts: &[Cuts; BANDS - 1],
        aligns: &[[Coef; 2]; BANDS - 1],
        gain: &[f32; BANDS],
        power: &mut [f32; BANDS],
    ) -> (f32, f32) {
        let (mut dry, mut rest) = self.cuts[0].split(x, &cuts[0]);
        power[0] += (dry * dry) as f32;
        let mut wet = dry * gain[0] as f64;
        for k in 1..BANDS - 1 {
            let (band, above) = self.cuts[k].split(rest, &cuts[k]);
            rest = above;
            power[k] += (band * band) as f32;
            let a = &aligns[k];
            let turned = self.dry[k - 1][0].process(dry, &a[0]);
            dry = self.dry[k - 1][1].process(turned, &a[1]) + band;
            let turned = self.wet[k - 1][0].process(wet, &a[0]);
            wet = self.wet[k - 1][1].process(turned, &a[1]) + band * gain[k] as f64;
        }
        power[BANDS - 1] += (rest * rest) as f32;
        (
            (dry + rest) as f32,
            (wet + rest * gain[BANDS - 1] as f64) as f32,
        )
    }
}

/// One band's static: its own source, cut to the band.
struct Hiss {
    rng: Rng,
    low: [Biquad; 4],
    high: Option<[Biquad; 4]>,
    low_cut: Cuts,
    high_cut: Cuts,
    /// One over the RMS the cut source comes out at.
    scale: f32,
    waver: Wander,
}

impl Hiss {
    #[inline]
    fn process(&mut self, crackle: f32) -> f32 {
        let mut x = (self.rng.next_bipolar() + crackle) as f64;
        x = steep(&mut self.low, x, &self.low_cut[0].hp, &self.low_cut[1].hp);
        if let Some(f) = &mut self.high {
            x = steep(f, x, &self.high_cut[0].lp, &self.high_cut[1].lp);
        }
        let waver = 1.0 + WAVER * self.waver.process(&mut self.rng, 2.5);
        x as f32 * self.scale * waver
    }

    /// The RMS of white noise in [-1, 1) through the two cuts, from their
    /// response summed across the spectrum.
    fn rms(&self) -> f32 {
        const POINTS: usize = 2048;
        let gain = |c: &Coef, w: f64| {
            let at = |b0: f64, b1: f64, b2: f64| {
                let re = b0 + b1 * w.cos() + b2 * (2.0 * w).cos();
                let im = b1 * w.sin() + b2 * (2.0 * w).sin();
                re * re + im * im
            };
            at(c.b0, c.b1, c.b2) / at(1.0, c.a1, c.a2)
        };
        let mut sum = 0.0;
        for i in 0..POINTS {
            let w = core::f64::consts::PI * (i as f64 + 0.5) / POINTS as f64;
            let mut g = 1.0;
            for c in &self.low_cut {
                g *= gain(&c.hp, w).powi(2);
            }
            if self.high.is_some() {
                for c in &self.high_cut {
                    g *= gain(&c.lp, w).powi(2);
                }
            }
            sum += g;
        }
        ((sum / POINTS as f64 / 3.0) as f32).sqrt()
    }
}

pub struct Radio {
    sample_rate: f32,
    cuts: [Cuts; BANDS - 1],
    aligns: [[Coef; 2]; BANDS - 1],
    splits: [Split; 2],
    lags: [[f32; BANDS]; 2],
    hiss: [Hiss; BANDS],
    /// Each band's followed power, the input's two sides averaged.
    power: [f32; BANDS],
    follow: f32,
    crackle: f32,
    crackle_decay: f32,
    rng: Rng,
    drift_walk: Wander,
    whistle_phase: f32,
    /// The small speaker: what it takes off the bottom and off the top.
    speaker_low: Filter,
    speaker_high: Filter,
    dial: [OnePole; 2],
    width: [OnePole; 2],
    static_level: OnePole,
    whistle: OnePole,
    drift: OnePole,
    mix: OnePole,
    primed: bool,
    /// Apart from `primed`, since a reset empties the speaker too.
    speaker_primed: bool,
}

/// The all-pass a crossover's two sides sum to.
fn all_pass(cut: &Cut) -> Coef {
    let (a1, a2) = (cut.lp.a1, cut.lp.a2);
    Coef {
        b0: a2,
        b1: a1,
        b2: 1.0,
        a1,
        a2,
    }
}

/// The two filters of the small speaker at one setting.
fn speaker_filters(amount: f32) -> [FilterParams; 2] {
    let at = |kind, from: f32, to: f32| FilterParams {
        cutoff_hz: from * (to / from).powf(amount),
        resonance: 0.0,
        kind,
        slope: FilterSlope::Db24,
        mix: (amount / SPEAKER_BLEND).min(1.0),
    };
    [
        at(FilterType::HighPass, 20.0, SPEAKER_LOW_HZ),
        at(FilterType::LowPass, 20_000.0, SPEAKER_HIGH_HZ),
    ]
}

impl Radio {
    pub fn new(sample_rate: f32) -> Self {
        Self::seeded(sample_rate, 0)
    }

    /// Seeded with `salt` mixed in (`rng::salt`); zero is `new`. The seed
    /// deals the bands' places, the static and the drift.
    pub fn seeded(sample_rate: f32, salt: u32) -> Self {
        let mut rng = Rng::new(0x0D1A_1000 ^ salt);
        let lags = deal(&mut rng);
        let top = sample_rate * NYQUIST_SHARE;
        let split_at = CROSSOVERS_HZ.map(|f| cuts(f.min(top), sample_rate));
        let aligns = core::array::from_fn(|k| [0, 1].map(|s| all_pass(&split_at[k][s])));
        let hiss = core::array::from_fn(|k| {
            let low_hz = if k == 0 {
                NOISE_LOW_HZ
            } else {
                CROSSOVERS_HZ[k - 1].min(top)
            };
            let high_cut = split_at.get(k).copied();
            let mut h = Hiss {
                rng: Rng::new(rng.next_u32()),
                low: Default::default(),
                high: high_cut.map(|_| Default::default()),
                low_cut: cuts(low_hz, sample_rate),
                high_cut: high_cut.unwrap_or_default(),
                scale: 1.0,
                waver: Wander::new(70.0, 40.0, sample_rate),
            };
            h.scale = 1.0 / h.rms().max(1e-3);
            h
        });
        let pole = |ms: f32| {
            let mut p = OnePole::new();
            p.set_time(ms, sample_rate);
            p
        };
        Self {
            sample_rate,
            cuts: split_at,
            aligns,
            splits: [Split::default(); 2],
            lags,
            hiss,
            power: [0.0; BANDS],
            follow: 1.0 - (-1.0 / (FOLLOW_MS * 0.001 * sample_rate)).exp(),
            crackle: 0.0,
            crackle_decay: (-1.0 / (CRACKLE_MS * 0.001 * sample_rate)).exp(),
            drift_walk: Wander::new(1200.0, 600.0, sample_rate),
            rng,
            whistle_phase: 0.0,
            speaker_low: Filter::new(sample_rate),
            speaker_high: Filter::new(sample_rate),
            dial: [pole(DIAL_MS); 2],
            width: [pole(DIAL_MS); 2],
            static_level: pole(20.0),
            whistle: pole(20.0),
            drift: pole(200.0),
            mix: pole(20.0),
            primed: false,
            speaker_primed: false,
        }
    }

    /// Forgets the audio it holds: the filters' memory, the followed level and
    /// any crackle. The dial, the drift and the seed carry on.
    pub fn reset(&mut self) {
        self.splits = [Split::default(); 2];
        // The next frame sets the speaker's filters again, from empty.
        self.speaker_primed = false;
        for h in &mut self.hiss {
            h.low = Default::default();
            h.high = h.high.map(|_| Default::default());
        }
        self.power = [0.0; BANDS];
        self.crackle = 0.0;
    }

    /// Where `band` gives way on one side of the station (0 below, 1 above),
    /// in reaches.
    pub fn lag(&self, side: usize, band: usize) -> f32 {
        self.lags[side][band]
    }

    /// How much of each band is signal, 0 to 1, with the dial at `dial`.
    pub fn band_gains(&self, dial: f32, width: f32) -> [f32; BANDS] {
        let lags = &self.lags[usize::from(dial > 0.0)];
        let u = dial.abs() / reach(width);
        core::array::from_fn(|k| 1.0 - smoothstep((u - lags[k]) / BAND_FADE))
    }

    pub fn process(&mut self, l: f32, r: f32, p: &RadioParams) -> (f32, f32) {
        let dial = p.dial.clamp(-1.0, 1.0);
        let width = p.width.clamp(0.0, 1.0);
        let static_level = p.static_level.clamp(0.0, 1.0);
        let whistle = p.whistle.clamp(0.0, 1.0);
        let drift = p.drift.clamp(0.0, 1.0);
        let speaker = p.speaker.clamp(0.0, 1.0);
        let mix_to = p.mix.clamp(0.0, 1.0);
        if !self.primed {
            self.dial.iter_mut().for_each(|s| s.reset(dial));
            self.width.iter_mut().for_each(|s| s.reset(width));
            self.static_level.reset(static_level);
            self.whistle.reset(whistle);
            self.drift.reset(drift);
            self.mix.reset(mix_to);
            self.primed = true;
        }
        let dial = self.dial[0].process(dial);
        let dial = self.dial[1].process(dial);
        let width = self.width[0].process(width);
        let width = self.width[1].process(width);
        let static_level = self.static_level.process(static_level);
        let whistle = self.whistle.process(whistle);
        let drift = self.drift.process(drift);
        let mix = self.mix.process(mix_to);
        // Snap the last of a fade to a true zero, as the chorus does.
        let mix = if mix_to <= 0.0 && mix < 1e-5 {
            self.mix.reset(0.0);
            0.0
        } else {
            mix
        };

        // Where the station is heard from: the dial, and the station's walk.
        let walk = self.drift_walk.process(&mut self.rng, 2.0);
        let dial = (dial + drift * DRIFT_REACH * walk).clamp(-1.0, 1.0);
        let off = dial.abs() / reach(width);
        let signal = self.band_gains(dial, width);
        // Constant power: signal on the sine, noise on the cosine, and both
        // ends exact.
        let mut gain = [0.0; BANDS];
        let mut noise = [0.0; BANDS];
        for k in 0..BANDS {
            (gain[k], noise[k]) = match signal[k] {
                g if g >= 1.0 => (1.0, 0.0),
                g if g <= 0.0 => (0.0, 1.0),
                g => (g * FRAC_PI_2).sin_cos(),
            };
        }

        let mut now = [0.0; BANDS];
        let inputs = [l, r];
        let mut dry = [0.0; 2];
        let mut wet = [0.0; 2];
        for ch in 0..2 {
            (dry[ch], wet[ch]) = self.splits[ch].process(
                inputs[ch] as f64,
                &self.cuts,
                &self.aligns,
                &gain,
                &mut now,
            );
        }
        let mut total = 0.0;
        for (held, now) in self.power.iter_mut().zip(now) {
            *held += self.follow * (0.5 * now - *held);
            if *held < 1e-20 || !held.is_finite() {
                *held = 0.0;
            }
            total += *held;
        }

        self.crackle *= self.crackle_decay;
        if self.crackle.abs() < 1e-9 {
            self.crackle = 0.0;
        }
        if self.rng.next_f32() < CRACKLE_HZ / self.sample_rate {
            self.crackle = CRACKLE_PEAK * self.rng.next_bipolar();
        }

        let ceiling = (CEILING_RMS * CEILING_RMS / total.max(1e-20)).min(1.0);
        // The sources run whether or not they are heard, so what comes in is
        // always the same static.
        let amount = static_level / STATIC_UNITY;
        let floor = FLOOR_RMS * FLOOR_RMS;
        let mut air = 0.0;
        for k in 0..BANDS {
            let hiss = self.hiss[k].process(self.crackle);
            if noise[k] > 0.0 {
                let own = OWN_SHARE * self.power[k] + (1.0 - OWN_SHARE) * COLOUR[k] * total;
                air += hiss * noise[k] * (own * ceiling).max(COLOUR[k] * floor).sqrt();
            }
        }
        air *= amount;

        let top = WHISTLE_MAX_HZ.min(self.sample_rate * NYQUIST_SHARE);
        self.whistle_phase += (dial * top) / self.sample_rate;
        self.whistle_phase -= self.whistle_phase.floor();
        // Nothing while locked, up over the near skirt, and a little further
        // back at the far ends of the dial.
        let near = smoothstep((off - LAG_FIRST) / 0.3);
        let far = 1.0 - 0.5 * smoothstep((dial.abs() - 0.5) * 2.0);
        let tone = (TAU * self.whistle_phase).sin()
            * whistle
            * near
            * far
            * WHISTLE_LEVEL
            * (total * ceiling).max(floor).sqrt();

        let [low, high] = speaker_filters(speaker);
        if !self.speaker_primed {
            self.speaker_low.reset(&low);
            self.speaker_high.reset(&high);
            self.speaker_primed = true;
        }
        let align = (mix / ALIGN_MIX).min(1.0);
        let [left, right] = wet.map(|w| w + air + tone);
        let (left, right) = self.speaker_low.process(left, right, &low);
        let (left, right) = self.speaker_high.process(left, right, &high);
        let heard = [left, right];
        let mut out = [0.0; 2];
        for ch in 0..2 {
            let base = inputs[ch] + align * (dry[ch] - inputs[ch]);
            out[ch] = base * (1.0 - mix) + heard[ch] * mix;
        }
        if mix == 0.0 {
            return (l, r);
        }
        (out[0], out[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Everything off but the dial: the station alone.
    fn bare(dial: f32) -> RadioParams {
        RadioParams {
            dial,
            width: 0.4,
            static_level: 0.0,
            whistle: 0.0,
            drift: 0.0,
            speaker: 0.0,
            mix: 1.0,
        }
    }

    /// The defaults at a full Mix, held still.
    fn full(dial: f32) -> RadioParams {
        RadioParams {
            dial,
            drift: 0.0,
            mix: 1.0,
            ..Default::default()
        }
    }

    fn sine(hz: f32) -> impl Fn(usize) -> f32 {
        move |i| (core::f64::consts::TAU * hz as f64 * i as f64 / SR as f64).sin() as f32
    }

    /// One tone near the middle of each band.
    const PARTIALS: [f32; BANDS] = [80.0, 212.0, 406.0, 742.0, 1342.0, 2400.0, 4382.0, 9000.0];

    fn partials(i: usize) -> f32 {
        PARTIALS.iter().map(|&f| 0.08 * sine(f)(i)).sum()
    }

    /// A chord with harmonics and a slow swell.
    fn chord(i: usize) -> f32 {
        let t = i as f32 / SR;
        let swell = 0.7 + 0.3 * (TAU * 1.5 * t).sin();
        [110.0, 277.0, 330.0]
            .iter()
            .flat_map(|&f| (1..12).map(move |h| (f * h as f32, 0.12 / h as f32)))
            .map(|(f, a)| a * (TAU * (f * t).fract()).sin())
            .sum::<f32>()
            * swell
    }

    fn hiss_input(i: usize) -> f32 {
        let mut x = (i as u32).wrapping_add(1).wrapping_mul(0x9E37_79B9);
        x ^= x >> 16;
        x = x.wrapping_mul(0x85EB_CA6B);
        x ^= x >> 13;
        x = x.wrapping_mul(0xC2B2_AE35);
        x ^= x >> 16;
        0.3 * (x as f32 / u32::MAX as f32 * 2.0 - 1.0)
    }

    /// The left side's output for `seconds`, after `skip` seconds of running.
    fn run(
        radio: &mut Radio,
        p: &RadioParams,
        input: impl Fn(usize) -> f32,
        skip: f32,
        seconds: f32,
    ) -> Vec<f32> {
        let from = (skip * SR) as usize;
        let to = from + (seconds * SR) as usize;
        let mut out = Vec::with_capacity(to - from);
        for i in 0..to {
            let x = input(i);
            let (l, r) = radio.process(x, x, p);
            assert!(l.is_finite() && r.is_finite());
            if i >= from {
                out.push(l);
            }
        }
        out
    }

    fn power(x: &[f32]) -> f32 {
        (x.iter().map(|&s| (s as f64) * (s as f64)).sum::<f64>() / x.len() as f64) as f32
    }

    fn db(ratio: f32) -> f32 {
        10.0 * ratio.max(1e-20).log10()
    }

    /// The power at one frequency, as a tone of that power would measure.
    fn at(x: &[f32], hz: f32) -> f32 {
        let w = core::f64::consts::TAU * hz as f64 / SR as f64;
        let c = 2.0 * w.cos();
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for &s in x {
            (a, b) = (s as f64 + c * a - b, a);
        }
        let mag2 = a * a + b * b - c * a * b;
        (2.0 * mag2 / (x.len() as f64 * x.len() as f64)) as f32
    }

    /// Each partial's level against the input's, in dB.
    fn levels(dial: f32, seed: u32) -> [f32; BANDS] {
        let mut radio = Radio::seeded(SR, seed);
        let out = run(&mut radio, &bare(dial), partials, 0.1, 0.25);
        PARTIALS.map(|f| db(at(&out, f) / (0.08 * 0.08 / 2.0)))
    }

    #[test]
    fn zero_mix_is_bit_exact() {
        let mut radio = Radio::new(SR);
        let p = RadioParams {
            dial: 0.3,
            static_level: 1.0,
            whistle: 1.0,
            drift: 1.0,
            ..Default::default()
        };
        for i in 0..48_000 {
            let (l, r) = (chord(i), -0.5 * hiss_input(i));
            assert_eq!(radio.process(l, r, &p), (l, r));
        }
    }

    #[test]
    fn a_mix_brought_down_lands_on_bit_exact() {
        let mut radio = Radio::new(SR);
        run(&mut radio, &full(0.4), chord, 0.0, 0.5);
        let off = RadioParams {
            mix: 0.0,
            ..full(0.4)
        };
        for i in 0..24_000 {
            let x = chord(i);
            let y = radio.process(x, x, &off);
            if i > 14_000 {
                assert_eq!(y, (x, x));
            }
        }
    }

    /// The split's tolerance: flat within 0.1 dB at every frequency, at any
    /// Mix from `ALIGN_MIX` up, with the phase turned.
    #[test]
    fn on_the_station_the_input_comes_through() {
        for mix in [ALIGN_MIX, 0.5, 1.0] {
            for hz in [
                30.0, 80.0, 150.0, 212.0, 300.0, 430.0, 550.0, 800.0, 1000.0, 1800.0, 2500.0,
                3200.0, 4800.0, 6000.0, 9000.0, 15_000.0,
            ] {
                let mut radio = Radio::new(SR);
                let p = RadioParams { mix, ..bare(0.0) };
                let out = run(&mut radio, &p, sine(hz), 0.5, 1.0);
                let level = db(power(&out) / 0.5);
                assert!(level.abs() < 0.1, "{hz} Hz at Mix {mix}: {level} dB");
            }
        }
        // Static and Whistle have nothing to add there either.
        let mut radio = Radio::new(SR);
        let mut plain = Radio::new(SR);
        let loud = RadioParams {
            static_level: 1.0,
            whistle: 1.0,
            ..bare(0.0)
        };
        let a = run(&mut radio, &loud, chord, 0.0, 0.5);
        let b = run(&mut plain, &bare(0.0), chord, 0.0, 0.5);
        assert_eq!(a, b);
    }

    #[test]
    fn far_off_the_station_none_of_the_input_is_left() {
        for (dial, width, drift) in [
            (1.0, 1.0, 0.0),
            (-1.0, 1.0, 0.0),
            (1.0, 1.0, 1.0),
            (-1.0, 1.0, 1.0),
            (0.5, 0.4, 0.0),
            (-0.5, 0.4, 0.0),
            (0.07, 0.0, 0.0),
        ] {
            let mut radio = Radio::new(SR);
            let p = RadioParams {
                width,
                drift,
                ..bare(dial)
            };
            let out = run(&mut radio, &p, chord, 0.0, 6.0);
            let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak == 0.0, "dial {dial} width {width}: {peak}");
        }
    }

    /// Where each band's tone comes back to within 6 dB, coming in from one
    /// side, in dial.
    fn arrivals(side: f32, seed: u32) -> [f32; BANDS] {
        let mut found = [0.0f32; BANDS];
        for step in (0..=40).rev() {
            let dial = step as f32 * 0.01;
            let level = levels(side * dial, seed);
            for k in 0..BANDS {
                if found[k] == 0.0 && level[k] > -6.0 {
                    found[k] = dial;
                }
            }
        }
        found
    }

    #[test]
    fn the_bands_arrive_at_different_points_and_differently_on_each_side() {
        for seed in [0, rng_salt(1), rng_salt(2)] {
            let below = arrivals(-1.0, seed);
            let above = arrivals(1.0, seed);
            for side in [below, above] {
                let mut sorted = side;
                sorted.sort_by(f32::total_cmp);
                for pair in sorted.windows(2) {
                    assert!(pair[1] - pair[0] >= 0.015, "bunched: {sorted:?}");
                }
                assert!(sorted[7] - sorted[0] > 0.2, "too close: {sorted:?}");
            }
            let differing = (0..BANDS)
                .filter(|&k| (below[k] - above[k]).abs() > 0.04)
                .count();
            assert!(differing >= 4, "alike: {below:?} and {above:?}");
        }
    }

    fn rng_salt(i: usize) -> u32 {
        crate::rng::salt(i)
    }

    #[test]
    fn near_the_station_a_missing_band_is_noise_in_its_own_band() {
        // Half a reach out, on each side.
        for dial in [-0.17f32, 0.17] {
            let mut radio = Radio::new(SR);
            let p = RadioParams {
                static_level: STATIC_UNITY,
                ..bare(dial)
            };
            let gains = radio.band_gains(dial, p.width);
            let clear: Vec<_> = (0..BANDS).filter(|&k| gains[k] == 1.0).collect();
            let gone: Vec<_> = (0..BANDS).filter(|&k| gains[k] == 0.0).collect();
            assert!(clear.len() >= 2 && gone.len() >= 2, "{gains:?}");
            let out = run(&mut radio, &p, partials, 1.0, 2.0);
            let tone = 0.08 * 0.08 / 2.0;
            for &k in &clear {
                let level = db(at(&out, PARTIALS[k]) / tone);
                assert!(level.abs() < 2.0, "band {k} clear: {level} dB");
            }
            for &k in &gone {
                // Its tone is gone, and a spread of noise as loud stands in
                // its band. Bins half a hertz apart across the middle of it.
                let low = if k == 0 {
                    60.0
                } else {
                    CROSSOVERS_HZ[k - 1] * 1.15
                };
                let high = CROSSOVERS_HZ.get(k).map_or(14_000.0, |f| f / 1.15);
                let level = db(at(&out, PARTIALS[k]) / tone);
                assert!(level < -12.0, "band {k} still tuned: {level} dB");
                let mut band = 0.0;
                let mut hz = low;
                while hz < high {
                    band += at(&out, hz);
                    hz += 0.5;
                }
                let level = db(band / tone);
                assert!((-7.0..4.0).contains(&level), "band {k} noise: {level} dB");
            }
        }
    }

    /// With Static at its default the level stays within 4 dB of the level on
    /// the station, at every place on the dial.
    #[test]
    fn loudness_holds_across_the_dial() {
        type Source = fn(usize) -> f32;
        let inputs: [(&str, Source); 3] = [
            ("chord", chord),
            ("noise", hiss_input),
            ("partials", partials),
        ];
        for (name, input) in inputs {
            for speaker in [0.0, 0.5] {
                let measure = |dial: f32| {
                    let mut radio = Radio::new(SR);
                    let p = RadioParams {
                        speaker,
                        ..full(dial)
                    };
                    db(power(&run(&mut radio, &p, input, 0.8, 0.7)))
                };
                let home = measure(0.0);
                for step in -10..=10 {
                    let dial = step as f32 * 0.1;
                    let off = measure(dial) - home;
                    println!("{name} speaker {speaker} dial {dial:+.2}: {off:+.2} dB");
                    assert!(off.abs() < 4.0, "{name} at {dial}: {off} dB");
                }
            }
        }
    }

    #[test]
    fn static_zero_leaves_the_missing_bands_silent_and_static_plays_over_silence() {
        let silent = |_| 0.0;
        let mut radio = Radio::new(SR);
        let out = run(&mut radio, &bare(0.8), silent, 0.0, 1.0);
        assert!(out.iter().all(|&s| s == 0.0));
        let mut radio = Radio::new(SR);
        let out = run(&mut radio, &full(0.8), silent, 1.0, 2.0);
        let level = db(power(&out));
        assert!((-45.0..-25.0).contains(&level), "{level} dBFS");
        // On the station silence stays silence.
        let mut radio = Radio::new(SR);
        let out = run(&mut radio, &full(0.0), silent, 0.0, 1.0);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn the_whistle_slides_down_to_nothing() {
        // The whistle alone: what it adds to the same radio without it.
        let whistle = |dial: f32| {
            let with = RadioParams {
                whistle: 1.0,
                ..bare(dial)
            };
            let a = run(&mut Radio::new(SR), &with, chord, 0.5, 1.0);
            let b = run(&mut Radio::new(SR), &bare(dial), chord, 0.5, 1.0);
            a.iter().zip(b).map(|(a, b)| a - b).collect::<Vec<f32>>()
        };
        let pitch = |x: &[f32]| {
            x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 * SR / x.len() as f32
        };
        let mut last = f32::MAX;
        for dial in [0.9, 0.6, 0.3, 0.15, 0.08] {
            for side in [-1.0, 1.0] {
                let hz = pitch(&whistle(side * dial));
                let want = dial * WHISTLE_MAX_HZ;
                assert!((hz - want).abs() < 0.02 * want, "{dial}: {hz} Hz");
            }
            assert!(dial * WHISTLE_MAX_HZ < last);
            last = dial * WHISTLE_MAX_HZ;
        }
        assert!(power(&whistle(0.3)) > 1e-3);
        assert_eq!(power(&whistle(0.0)), 0.0);
        assert_eq!(power(&whistle(0.02)), 0.0);
    }

    #[test]
    fn width_runs_from_a_knife_edge_to_easy_to_find() {
        let clear = |dial: f32, width: f32| {
            Radio::new(SR)
                .band_gains(dial, width)
                .iter()
                .all(|&g| g == 1.0)
        };
        assert!(clear(0.0, 0.0) && !clear(0.01, 0.0));
        assert!(clear(0.04, 1.0) && clear(-0.04, 1.0));
    }

    #[test]
    fn drift_wanders_the_station_and_none_holds_it() {
        // Parked where the bands are on their way in.
        let spread = |drift: f32| {
            let mut radio = Radio::new(SR);
            let p = RadioParams { drift, ..bare(0.1) };
            let out = run(&mut radio, &p, partials, 0.5, 20.0);
            let windows: Vec<f32> = out.chunks(24_000).map(|c| db(power(c))).collect();
            windows.iter().copied().fold(f32::MIN, f32::max)
                - windows.iter().copied().fold(f32::MAX, f32::min)
        };
        let (held, loose) = (spread(0.0), spread(1.0));
        assert!(held < 0.1, "{held} dB");
        assert!(loose > 3.0, "{loose} dB");
    }

    /// The largest step between samples while `dial` moves as `path` says.
    fn worst_step(path: impl Fn(f32) -> f32, width: f32) -> f32 {
        let mut radio = Radio::new(SR);
        let (mut prev, mut worst) = (0.0f32, 0.0f32);
        for i in 0..96_000 {
            let x = 0.5 * sine(220.0)(i);
            let p = RadioParams {
                width,
                ..bare(path(i as f32 / SR))
            };
            let (y, _) = radio.process(x, x, &p);
            if i > 100 {
                worst = worst.max((y - prev).abs());
            }
            prev = y;
        }
        worst
    }

    #[test]
    fn moving_the_dial_does_not_click() {
        let input = 0.5 * TAU * 220.0 / SR;
        for width in [0.0, 0.4, 1.0] {
            for worst in [
                // A slow sweep, a fast one, and jumps across the station as a
                // square LFO makes.
                worst_step(|t| t - 1.0, width),
                worst_step(|t| (TAU * 6.0 * t).sin(), width),
                worst_step(
                    |t| {
                        if ((t * 4.0) as u32).is_multiple_of(2) {
                            -0.9
                        } else {
                            0.0
                        }
                    },
                    width,
                ),
                worst_step(
                    |t| {
                        if ((t * 4.0) as u32).is_multiple_of(2) {
                            -0.3
                        } else {
                            0.3
                        }
                    },
                    width,
                ),
            ] {
                assert!(
                    worst < 2.0 * input,
                    "width {width}: {worst} against {input}"
                );
            }
        }
    }

    #[test]
    fn turning_every_control_stays_smooth() {
        // With static and whistle the output is noise, so the yardstick is the
        // same radio held still at the loudest of it.
        let steps = |moving: bool| {
            let mut radio = Radio::new(SR);
            let (mut prev, mut worst) = (0.0f32, 0.0f32);
            for i in 0..192_000 {
                let t = i as f32 / 192_000.0;
                let v = if moving { t } else { 1.0 };
                let p = RadioParams {
                    dial: 1.0 - 2.0 * v + if moving { 0.0 } else { 1.3 },
                    width: v,
                    static_level: v,
                    whistle: v,
                    drift: v,
                    speaker: v,
                    mix: v,
                };
                let x = 0.5 * sine(220.0)(i);
                let (y, _) = radio.process(x, x, &p);
                if i > 100 {
                    worst = worst.max((y - prev).abs());
                }
                prev = y;
            }
            worst
        };
        assert!(steps(true) < 0.5, "{}", steps(true));
    }

    #[test]
    fn no_dc_and_bounded_whatever_it_is_fed() {
        for sr in [22_050.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut radio = Radio::new(sr);
            let mut rng = Rng::new(9);
            let mut sum = 0.0f64;
            let n = (3.0 * sr) as usize;
            for i in 0..n {
                let p = RadioParams {
                    dial: if i % 20_000 < 10_000 { 0.2 } else { -0.7 },
                    width: 0.5,
                    static_level: 1.0,
                    whistle: 1.0,
                    drift: 1.0,
                    speaker: if i % 50_000 < 25_000 { 0.0 } else { 1.0 },
                    mix: 1.0,
                };
                let x = if i < n / 2 { rng.next_bipolar() } else { 0.0 };
                let (l, r) = radio.process(x, x, &p);
                assert!(l.is_finite() && r.is_finite());
                assert!(l.abs() <= 4.0 && r.abs() <= 4.0, "{sr}: {l} {r}");
                sum += l as f64;
            }
            assert!((sum / n as f64).abs() < 2e-3, "{sr}: DC {}", sum / n as f64);
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_render() {
        let render = |seed| {
            let mut radio = Radio::seeded(SR, seed);
            let p = RadioParams {
                drift: 1.0,
                ..full(0.2)
            };
            run(&mut radio, &p, chord, 0.0, 2.0)
        };
        assert_eq!(render(0), render(0));
        assert_ne!(render(0), render(rng_salt(1)));
    }

    #[test]
    fn reset_forgets_the_sound() {
        let mut radio = Radio::new(SR);
        run(&mut radio, &full(0.0), hiss_input, 0.0, 0.5);
        radio.reset();
        let out = run(&mut radio, &full(0.0), |_| 0.0, 0.0, 1.0);
        assert!(out.iter().all(|&s| s == 0.0));
    }
}

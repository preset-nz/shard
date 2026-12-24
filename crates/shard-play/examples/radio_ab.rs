//! Renders Radio at the settings worth hearing:
//! `cargo run --release -p shard-play --example radio_ab -- <out dir> <source.wav>`.
//!
//! The source is looped to 15 s. Every clip is stereo at the source's sample
//! rate and at the same RMS, so none wins by being louder.

use shard_dsp::radio::{Radio, RadioParams};
use std::f32::consts::TAU;

const SECONDS: f32 = 15.0;
/// What every clip is brought to, and the highest peak it may have.
const RMS: f32 = 0.1;
const PEAK: f32 = 0.95;

/// A WAV as stereo frames, and its sample rate.
fn load(path: &str) -> (Vec<(f32, f32)>, f32) {
    let mut r = hound::WavReader::open(path).expect("a readable WAV");
    let spec = r.spec();
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let full = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.unwrap() as f32 / full)
                .collect()
        }
    };
    let ch = spec.channels as usize;
    let frames = raw.chunks(ch).map(|f| (f[0], f[ch - 1])).collect();
    (frames, spec.sample_rate as f32)
}

fn write(path: &str, frames: &[(f32, f32)], sr: f32) {
    let n = frames.len();
    let power: f32 = frames.iter().map(|(l, r)| 0.5 * (l * l + r * r)).sum();
    let peak = frames
        .iter()
        .fold(0.0f32, |m, (l, r)| m.max(l.abs()).max(r.abs()));
    let gain = (RMS / (power / n as f32).sqrt()).min(PEAK / peak);
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sr as u32,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).expect("a writable WAV");
    let fade = (0.02 * sr) as usize;
    for (i, (l, r)) in frames.iter().enumerate() {
        let edge = (i.min(n - 1 - i) as f32 / fade as f32).min(1.0);
        for s in [l, r] {
            let v = s * gain * edge;
            w.write_sample((v * 8_388_607.0) as i32).unwrap();
        }
    }
    w.finalize().unwrap();
    println!("{path}: gain {:.2}", gain);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("an output folder");
    let (source, sr) = load(&args.next().expect("a source WAV"));
    std::fs::create_dir_all(&dir).expect("the folder");
    // The source's own pauses are cut to nothing, so no part of the dial is
    // only ever heard over silence.
    let block = (0.05 * sr) as usize;
    let source: Vec<_> = source
        .chunks(block)
        .filter(|b| b.iter().any(|(l, r)| l.abs().max(r.abs()) > 0.002))
        .flatten()
        .copied()
        .collect();
    let frames = (SECONDS * sr) as usize;
    let dry: Vec<_> = source.iter().copied().cycle().take(frames).collect();
    write(&format!("{dir}/1-dry.wav"), &dry, sr);

    // Every setting at its default but Mix, and what each clip says.
    let base = RadioParams {
        mix: 1.0,
        ..Default::default()
    };
    let held = RadioParams { drift: 0.0, ..base };
    type Settings = Box<dyn Fn(f32) -> RadioParams>;
    let clips: [(&str, Settings); 5] = [
        (
            "2-sweep-left-to-right",
            Box::new(move |t| RadioParams {
                dial: -1.0 + 2.0 * t / SECONDS,
                ..base
            }),
        ),
        (
            "3-just-below-the-station",
            Box::new(move |_| RadioParams {
                dial: -0.15,
                ..held
            }),
        ),
        (
            "4-just-above-the-station",
            Box::new(move |_| RadioParams { dial: 0.15, ..held }),
        ),
        (
            "5-on-station-drift-60",
            Box::new(move |_| RadioParams { drift: 0.6, ..base }),
        ),
        (
            "6-scanned-by-a-sine-lfo",
            Box::new(move |t| RadioParams {
                dial: 0.6 * (TAU * 0.2 * t).sin(),
                ..base
            }),
        ),
    ];
    for (name, at) in clips {
        let mut radio = Radio::new(sr);
        let out: Vec<_> = dry
            .iter()
            .enumerate()
            .map(|(i, &(l, r))| radio.process(l, r, &at(i as f32 / sr)))
            .collect();
        write(&format!("{dir}/{name}.wav"), &out, sr);
    }
}

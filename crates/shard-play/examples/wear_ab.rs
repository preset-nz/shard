//! Renders Wear's Speed and Snag at the settings worth hearing:
//! `cargo run --release -p shard-play --example wear_ab -- <out dir> <name=source.wav>...`.
//!
//! Each source is looped to 15 s and put through every setting. Every clip is
//! at the same RMS. Each setting also runs a 1 kHz tone, which moves as the
//! clips do, and prints how far its pitch went and when the tape snagged.

use shard_dsp::{Wear, WearParams};
use std::f32::consts::TAU;

const SECONDS: f32 = 15.0;
/// Run before anything is kept, so Speed has arrived.
const PREROLL: f32 = 8.0;
const RMS: f32 = 0.1;
const PEAK: f32 = 0.95;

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
            w.write_sample((s * gain * edge * 8_388_607.0) as i32)
                .unwrap();
        }
    }
    w.finalize().unwrap();
    println!(
        "{path}: RMS {:.3}, peak {:.2}",
        gain * (power / n as f32).sqrt(),
        gain * peak
    );
}

/// The pitch of a 1 kHz tone through `p`: its range in cents, the share of
/// the time it was beyond 10 cents, and the stretches it sagged below -80.
fn measure(p: &WearParams, sr: f32) {
    let mut w = Wear::new(sr);
    let (mut prev, mut last) = (0.0f32, None::<f64>);
    let mut track = Vec::new();
    let skip = (PREROLL * sr) as usize;
    for i in 0..skip + (SECONDS * sr) as usize {
        let turns = (i as f64 * 1000.0 / sr as f64).fract() as f32;
        let x = 0.5 * (TAU * turns).sin();
        let (y, _) = w.process(x, x, p);
        if i > 0 && prev < 0.0 && y >= 0.0 {
            let at = i as f64 - 1.0 + (-prev / (y - prev)) as f64;
            if let Some(l) = last {
                let cents = 1200.0 * (sr / (at - l) as f32 / 1000.0).log2();
                if at > skip as f64 {
                    track.push((((at - skip as f64) / sr as f64) as f32, cents));
                }
            }
            last = Some(at);
        }
        prev = y;
    }
    let low = track.iter().fold(0.0f32, |m, v| m.min(v.1));
    let high = track.iter().fold(0.0f32, |m, v| m.max(v.1));
    let away = track.iter().filter(|v| v.1.abs() > 10.0).count() as f32 / track.len() as f32;
    let mut sags: Vec<(f32, f32, f32)> = Vec::new();
    for &(t, c) in track.iter().filter(|v| v.1 < -80.0) {
        match sags.last_mut() {
            Some(s) if t - s.1 < 0.1 => {
                s.1 = t;
                s.2 = s.2.min(c);
            }
            _ => sags.push((t, t, c)),
        }
    }
    println!(
        "  pitch {low:+.0} to {high:+.0} cents, beyond 10 cents {:.0}% of the time, {} sags",
        away * 100.0,
        sags.len()
    );
    for (from, to, deepest) in sags {
        println!(
            "    at {from:.1} s for {:.2} s, {deepest:.0} cents",
            to - from
        );
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("an output folder");
    std::fs::create_dir_all(&dir).expect("the folder");
    // Today's Wear at a full mix, then only the rows named moved.
    let today = WearParams {
        mix: 1.0,
        ..WearParams::default()
    };
    let full = WearParams { wow: 1.0, ..today };
    let settings = [
        ("1-todays-wear-wow100", full),
        ("2-speed-0.1hz-wow100", WearParams { speed: 0.1, ..full }),
        ("3-speed-1.5hz-wow100", WearParams { speed: 1.5, ..full }),
        ("4-speed-4hz-wow100", WearParams { speed: 4.0, ..full }),
        ("5-snag-30", WearParams { snag: 0.3, ..today }),
        ("6-snag-60", WearParams { snag: 0.6, ..today }),
        ("7-snag-100", WearParams { snag: 1.0, ..today }),
        (
            "8-both-speed-2hz-snag-70",
            WearParams {
                speed: 2.0,
                snag: 0.7,
                ..full
            },
        ),
    ];
    for source in args {
        let (name, path) = source.split_once('=').expect("name=source.wav");
        let (frames, sr) = load(path);
        // The dry take starts after the preroll too, so all takes are in step.
        let skip = (PREROLL * sr) as usize;
        let looped: Vec<(f32, f32)> = (skip..skip + (SECONDS * sr) as usize)
            .map(|i| frames[i % frames.len()])
            .collect();
        write(&format!("{dir}/{name}-0-dry.wav"), &looped, sr);
        for (label, p) in &settings {
            let mut w = Wear::new(sr);
            let out: Vec<_> = (0..skip + looped.len())
                .map(|i| {
                    let (l, r) = frames[i % frames.len()];
                    w.process(l, r, p)
                })
                .skip(skip)
                .collect();
            write(&format!("{dir}/{name}-{label}.wav"), &out, sr);
        }
    }
    for (label, p) in &settings {
        println!("{label}");
        measure(p, 48_000.0);
    }
}

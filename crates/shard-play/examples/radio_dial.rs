//! Plays any WAV through Radio while the dial moves, so a song can be tuned in
//! at its start and lost at its end:
//! `cargo run --release -p shard-play --example radio_dial -- <in.wav> <out.wav> "<keys>"`.
//!
//! Keys are `seconds,dial,mix,speaker`, separated by spaces, with straight
//! lines between them. Dial runs from -1 to 1, and 0 is on the station.
//! `"0,-1,1,0.7 3,0,1,0.7 5,0,0,0.7"` finds the song over three seconds, then
//! opens up to the plain sound over two. The level is left as Radio makes it.

use shard_dsp::radio::{Radio, RadioParams};

/// Seconds, dial, mix, speaker.
type Key = [f32; 4];

fn keys(text: &str) -> Vec<Key> {
    let keys: Vec<Key> = text
        .split_whitespace()
        .map(|key| {
            let parts: Vec<f32> = key
                .split(',')
                .map(|v| v.parse().expect("a number in a key"))
                .collect();
            parts.try_into().expect("seconds,dial,mix,speaker")
        })
        .collect();
    assert!(!keys.is_empty(), "at least one key");
    assert!(
        keys.windows(2).all(|k| k[0][0] <= k[1][0]),
        "keys in order of time"
    );
    keys
}

/// The settings at a time: held before the first key and after the last.
fn at(keys: &[Key], t: f32) -> Key {
    let i = keys.iter().rposition(|k| k[0] <= t).unwrap_or(0);
    let (a, b) = (keys[i], keys[(i + 1).min(keys.len() - 1)]);
    let along = if b[0] > a[0] {
        ((t - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0)
    } else {
        0.0
    };
    std::array::from_fn(|n| a[n] + (b[n] - a[n]) * along)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let source = args.next().expect("a source WAV");
    let target = args.next().expect("a WAV to write");
    let keys = keys(&args.next().expect("the keys"));

    let mut r = hound::WavReader::open(&source).expect("a readable WAV");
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
    let sr = spec.sample_rate as f32;
    let out = hound::WavSpec {
        channels: 2,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&target, out).expect("a writable WAV");
    let mut radio = Radio::new(sr);
    for (i, f) in raw.chunks_exact(ch).enumerate() {
        let [_, dial, mix, speaker] = at(&keys, i as f32 / sr);
        let p = RadioParams {
            dial,
            mix,
            speaker,
            ..Default::default()
        };
        let (l, r) = radio.process(f[0], f[ch - 1], &p);
        w.write_sample(l).unwrap();
        w.write_sample(r).unwrap();
    }
    w.finalize().unwrap();
}

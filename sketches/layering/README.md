---
title: Layering sketches
type: knowledge
status: draft
project: shard
updated: 2026-12-25
---

# Layering sketches

Layering with what Shard has today: **one track per layer**. Each track plays its own patch, with its own generators and its own effect chain. The arrangement sums the tracks. No new engine code.

Open a `.shard` file in Shard and press play. Mute and solo tracks to hear each layer on its own. Each `.json` beside it is the sketch it was written from; edit one and rewrite it:

```sh
just shard-write sketches/layering/drone-three-layers.json sketches/layering/drone-three-layers.shard
```

## The files

| File | Layers | What it shows |
|---|---|---|
| `drone-three-layers` | Sub (FM, low-passed, light drive) · Body (FM at ratio 1.5, chorus, hall) · Air (the built-in drone through a pitched grain cloud, wear, long reverb) | A drone as three patches, each shaped on its own, then summed |
| `drone-industrial` | Low (FM with feedback, ladder, fuzz) · Beat (FM detuned a few cents from Low, flanger, echo) · Grit (brown noise and dust, band-pass, crush, plate) | Detuning two layers against each other; noise as a layer |
| `drums-layered` | Thump (FM kick body, driven) · Clap (band-passed noise, plate) · Boom (the kit's kick, tuned down, long decay) · Kit (the kit, tuned up, short decay) | One drum built from several sources on the same steps |
| `drums-with-a-sample.json` | as `drums-layered`, plus a fifth kit lane playing a WAV | Sample layering. Point `material` at a real file, then write it |
| `drone-two-tracks` | Echo and Sweep (one drone patch on two tracks: a delay on one, drive and flanger on the other) · Kit (hall reverb) | Effects per track. Bars 1–2 are Echo alone, bars 3–4 Sweep alone with the same notes, bar 9 is the drums |

The drones use Length *Loop*, one step on step one of a 64-step track, and slow attacks and releases. Each layer swells in over a few seconds, then holds.

## What this tells us

- **Effects per layer work now,** as tracks, and a track has effects of its own, so two layers can share a patch. What's missing is seeing a stack of tracks as one sound, and saving it as one thing.
- **The fixed kit is one source among several.** A drum can be an FM patch, a noise patch, a kit voice or a sample lane, stacked on the same steps. That makes the synth kit a layer, not the whole drum sound.
- **Laptop speakers hide Sub and Boom.** Both sit below 100 Hz. Check them on headphones.

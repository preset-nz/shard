---
title: Radio
node: radio
group: effect
category: filter
summary: "A station on a dial: static and a whistle until it is tuned in, coming through a band at a time."
---

# Radio

<!-- generated:begin — preset-docs rewrites this block; write outside it -->
A station on a dial: static and a whistle until it is tuned in, coming through a band at a time.

| Control | Range | Default | What it does |
|---|---|---|---|
| Radio | on or off | on | A station on a dial: static and a whistle until it is tuned in, coming through a band at a time. |
| Mix | 0% to 100% | 0% | How much of the radio is blended with the clean. |
| Dial | -100% to 100% | 0% | Where the dial is; the middle is right on the station, and the further off, the more static. |
| Width | 0% to 100% | 40% | How much of the dial the station covers, from a knife edge to easy to find. |
| Static | 0% to 100% | 60% | How loud the noise is where the station isn't. |
| Whistle | 0% to 100% | 25% | The tone that slides down to nothing as the dial comes onto the station. |
| Drift | 0% to 100% | 15% | The station wanders, so a good setting does not stay good. |
| Speaker | 0% to 100% | 50% | From the full range to the middle that a small speaker plays. |
<!-- generated:end -->

## Using it

Radio treats the sound as a station on a dial. Away from it there is static and a whistle. Closer in, the sound comes through in eight bands, each at its own point, so parts of it are clear while others are still hiss. On the station it is clean.

- **Mix** is usually full.
- **Dial** is where the dial is, with the station in the middle. Which bands come in late is different on each side, so tuning up to it sounds unlike tuning down to it.
- **Width** is how much of the dial the station takes up. Low, it is a knife edge; high, it is easy to find.
- **Static** is the noise in the bands that have not come in. At 0% those bands are silent.
- **Whistle** is a tone that falls in pitch as the dial nears the station and stops once it is there.
- **Drift** lets the station wander, so a clean setting slips now and then.
- **Speaker** narrows everything, static included, to what a small speaker plays. At 0% the range is full.

To scan the dial, link an LFO to **Dial**. The Width and the LFO's range decide how long each pass spends on the station.

Static keeps playing where the sound falls silent. In a patch the envelope still closes over it.

## Examples

<!-- examples:begin — `just examples` rewrites this block; write outside it -->
*Dry: the sample with nothing on it.*

<audio controls preload="none" src="audio/dry.m4a"></audio>

*Tuning in: Mix 100%, Dial swept from -60% to 0%.*

<audio controls preload="none" src="audio/radio-1.m4a"></audio>

*Not quite there: Mix 100%, Dial 17%.*

<audio controls preload="none" src="audio/radio-2.m4a"></audio>
<!-- examples:end -->

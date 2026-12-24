---
title: Wear
node: wear
group: effect
category: distortion
summary: "Tape that has been looked after badly: pitch wobble, lurching, level dropouts and a dulled top end."
---

# Wear

<!-- generated:begin — preset-docs rewrites this block; write outside it -->
Tape that has been looked after badly: pitch wobble, lurching, level dropouts and a dulled top end.

| Control | Range | Default | What it does |
|---|---|---|---|
| Wear | on or off | on | Tape that has been looked after badly: pitch wobble, lurching, level dropouts and a dulled top end. |
| Mix | 0% to 100% | 0% | How much worn sound is blended with the clean. |
| Wow | 0% to 100% | 40% | Slow pitch bends, like a warped reel. |
| Speed | 0.1 Hz to 4 Hz | 0.4 Hz | How fast Wow sways, from a warped reel to a seasick wobble. |
| Flutter | 0% to 100% | 30% | A fast, small tremble in the pitch. |
| Unstable | 0% to 100% | 0% | Lurches the pitch along a chaotic path that never repeats. |
| Snag | 0% to 100% | 0% | The tape catches now and then: the pitch sags, holds, slips free and hurries to catch up. |
| Dropouts | 0% to 100% | 20% | How often and how deeply the level dips, as if the tape lost contact. |
| Dull | 0% to 100% | 40% | Closes a low-pass that follows the level, so quiet parts go muffled. |
<!-- generated:end -->

## Using it

Wear degrades the sound the way badly kept tape does: the pitch wobbles and lurches, the level dips and the top end dulls. It is for aged, unreliable material.

- **Mix** is usually full, since the pitch movement is what you hear.
- **Wow** is a slow pitch bend, like a warped reel.
- **Speed** is how fast Wow sways, from 0.1 to 4 Hz. Turning it up past 0.4 Hz makes the sway quicker without bending further: with Wow full, the pitch stays within 40 cents at any speed. Below 0.4 Hz the bend gets shallower as well as slower. A big turn of Speed takes a second or a few to arrive, so the turn itself does not swoop.
- **Flutter** is a fast, small tremble in the pitch.
- **Unstable** lurches the pitch along a path that never repeats. The sound sags and slides when it is raised.
- **Snag** is the tape catching. The pitch sags by up to three semitones, holds, then slips free and runs a little sharp until it has caught up. Snags come at random times, about three a minute at the bottom of the control and one every two seconds at full, and they go deeper as it is raised. Both sides catch together. A snag already under way finishes even if you turn Snag down.
- **Dropouts** is how often and how deeply the level dips.
- **Dull** darkens the sound, and quiet parts more than loud ones.

The worn cassette sound is the defaults at a full Mix. Raise Wow, Unstable and Dropouts for the Failing tape example below. Seasick and Catching are Speed and Snag on their own.

## Examples

<!-- examples:begin — `just examples` rewrites this block; write outside it -->
*Dry: the sample with nothing on it.*

<audio controls preload="none" src="audio/dry.m4a"></audio>

*Worn cassette: Mix 100%.*

<audio controls preload="none" src="audio/wear-1.m4a"></audio>

*Failing tape: Mix 100%, Wow 80%, Unstable 70%, Dropouts 60%.*

<audio controls preload="none" src="audio/wear-2.m4a"></audio>

*Seasick: Mix 100%, Wow 100%, Speed 2 Hz.*

<audio controls preload="none" src="audio/wear-3.m4a"></audio>

*Catching: Mix 100%, Snag 100%.*

<audio controls preload="none" src="audio/wear-4.m4a"></audio>
<!-- examples:end -->

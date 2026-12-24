---
title: Track
node: track
group: arrangement
summary: A pattern of notes that plays one patch as a melody.
---

# Track

<!-- generated:begin — preset-docs rewrites this block; write outside it -->
A pattern of notes that plays one patch as a melody.

| Control | Range | Default | What it does |
|---|---|---|---|
| Level | 0 to 2 | 1 | The track's fader; 1 leaves the patch as it is. |
| Name | text | empty | What the track is called; empty shows its place. |
| Mute | on or off | off | Silences the track. Kept in the file, not in the undo history. |
| Solo | on or off | off | Plays only the soloed tracks. Kept in the file, not in the undo history. |
| Preview | on or off | off | Draws the notes inside the track's clips. Kept in the file, not in the undo history. |
| Duck depth | 0 to 1 | 0.75 | How far a full-strength step on the key track dips this track; 1 is silence. |
| Duck release | 10 ms to 1 s | 200 ms | How long the dip takes to come back. |
| Key only | on or off | off | Silences this track while its steps still dip whatever it ducks. |

References: `track.patch`, `track.duck`.
<!-- generated:end -->

## Using it

A track plays one patch. It can also have effects of its own, which only that track goes through. Two tracks can play the same patch and sound different: a delay on one, a flanger on the other. An effect in the patch itself is heard on every track that plays it.

Select the track. At the foot of its card, under **Effects**, press **+** and pick one. It arrives with Mix at 0, so raise Mix to hear it.

- Each effect is a row with its switch, its name and its Mix.
- Click a row to open its controls. Escape, or a click on the track's name, closes them.
- With a row selected, the **Effect** menu has **Move Earlier** (Opt+Up), **Move Later** (Opt+Down) and **Remove Effect**. Effects run from the first to the last.
- A track takes up to sixteen, and two of each kind.

A control on a track's effect can follow a global [LFO](lfo.md). Right-click it and pick one, or **New global LFO**. Two tracks that follow the same LFO move together. The LFOs and envelopes inside a patch can't reach a track's effects.

The track's effects come after the patch and before ducking, mute, solo and the fader. So muting a track silences its reverb too, and a ducked track takes its echoes down with it.

Stop cuts a track's tails off. When the loop goes round, they ring on into the start. A take recorded from a track includes its effects. In the Patch view the patch plays on its own, without any track's effects.

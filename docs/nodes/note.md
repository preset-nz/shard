---
title: Note
node: note
group: arrangement
summary: One note in a pattern; in a drums track's pattern, one hit on a lane.
---

# Note

<!-- generated:begin — preset-docs rewrites this block; write outside it -->
One note in a pattern; in a drums track's pattern, one hit on a lane.

| Control | Range | Default | What it does |
|---|---|---|---|
| On | on or off | on | Whether the note plays. A step switched off keeps its note, silent. |
| Start | 0 ticks to 16777216 ticks | 0 ticks | Where the note begins in its pattern, in ticks; 240 to a sixteenth. |
| Length | 0 ticks to 16777216 ticks | 0 ticks | How long the note is held, in ticks. Zero is the patch's own Hold time, and a hit plays out. |
| Pitch | -24 st to 24 st | 0 st | How far the note is moved from the sample's own pitch. |
| Velocity | 0 to 127 | 127 | How hard the note is hit, as MIDI counts it; a hit is 1 or more. |

References: `note.lane`.
<!-- generated:end -->

## Using it

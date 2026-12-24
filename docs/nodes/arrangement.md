---
title: Arrangement
node: arrangement
group: arrangement
summary: "The level above the patches: tempo, swing and the tracks of notes that play them."
---

# Arrangement

<!-- generated:begin — preset-docs rewrites this block; write outside it -->
The level above the patches: tempo, swing and the tracks of notes that play them.

| Control | Range | Default | What it does |
|---|---|---|---|
| Tempo | 40 BPM to 240 BPM | 120 BPM | How fast the steps play, in beats a minute. |
| Swing | 0 to 0.5 | 0 | How far the even steps are pushed late, as a fraction of a sixteenth; 0 is straight. |
| Format | 1 to 3 | 1 | Which shape the file's tracks are in: 1 holds steps, 2 holds notes, 3 holds patterns and clips. A new session is 3; an older file is upgraded when it opens. |
<!-- generated:end -->

## Using it

Effects can sit in three places:

- **In a patch**, heard on every track that plays it.
- **On a [track](track.md) or [drum track](drums.md)**, heard on that track alone.
- **On the arrangement**, over all the tracks together.

The sound goes through them in that order.

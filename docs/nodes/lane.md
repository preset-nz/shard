---
title: Lane
node: lane
group: arrangement
summary: "One row of a drums track's grid: a named drum and the hits it plays."
---

# Lane

<!-- generated:begin — preset-docs rewrites this block; write outside it -->
One row of a drums track's grid: a named drum and the hits it plays.

| Control | Range | Default | What it does |
|---|---|---|---|
| Name | text | empty | What the lane is called in the grid. |
| Plays | kick, snare, hat, material | kick | The synthesised drum the lane plays, or a material. |

References: `lane.material`.
<!-- generated:end -->

## Using it

A lane is one drum of the kit on a [Drums](drums.md) track. It has a row in the track's grid, with its name, its **Plays** picker, and its hits. A new drums track starts with Kick, Snare, Hat closed, and Hat open. A kit holds up to eight lanes.

The lane commands are in **Track ▸ Kit**. Click a lane's name to select it.

### To add a lane

Select the drums track and choose **Track ▸ Kit ▸ Add Lane**. The new lane goes at the bottom of the grid. It is silent until you pick what it plays.

### To rename a lane

1. Double-click the lane's name.
2. Type the new name and press Return. Escape keeps the old one.

### To move a lane

Select the lane and choose **Track ▸ Kit ▸ Move Lane Up** or **Move Lane Down**. Its hits move with it.

### To remove a lane

Select the lane and press Delete, or choose **Track ▸ Kit ▸ Remove Lane**. Its hits go with it.

### To choose what a lane plays

Pick from the **Plays** list on the lane's row.

- **Kick**, **Snare**, **Hat** are synthesised drums. The track's Tune and Decay shape them.
- **A material**, listed by its name, plays once on each hit, from its trim start to its trim end. The next hit on the lane cuts it off. The material's octave and the track's Tune set its pitch. Decay leaves it alone.

**No material** means the lane has nothing to play.

### To extract a material to a lane

1. Choose **View ▸ Patch** and find the material's waveform.
2. Shift-drag across the part you want, or click the numbered tab of a region already marked.
3. Choose **File ▸ Extract Region** (⌘E). The region is saved as a new material.
4. Go back with **View ▸ Track** and pick the new material in the lane's **Plays** list.

## See also

- [Drums](drums.md)
- [Note](note.md)

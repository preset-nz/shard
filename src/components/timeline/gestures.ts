/**
 * What a press on the timeline takes hold of, and what a drag from there would
 * do (epic 64, story 8): the ghost to draw and the one edit to send on release.
 * Pure, in ticks, snapped to whole bars. What an edit does to the clips it
 * lands on follows `clips.rs`: they are trimmed, split or removed.
 */

import type { ClipEdit, Timeline, TimelineClip } from '@/audio';
import { BAR_TICKS, type Block, type Viewport, xOf } from './timelineMath';

/** A lane's height and the space above the first, as drawn. */
export const LANE_H = 24;
export const LANE_TOP = 4;
/** How far a press may wander and still be a click. */
export const CLICK_PX = 3;
/** How near an end a press takes hold of it. */
export const EDGE_PX = 6;
/** The furthest a clip or the loop reaches: `SONG_BARS_MAX` bars. */
export const SONG_END = 4096 * BAR_TICKS;

export const barFloor = (tick: number) => Math.floor(tick / BAR_TICKS) * BAR_TICKS;
const barCeil = (tick: number) => Math.ceil(tick / BAR_TICKS) * BAR_TICKS;
const barRound = (tick: number) => Math.round(tick / BAR_TICKS) * BAR_TICKS;
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));
const mod = (n: number, m: number) => ((n % m) + m) % m;

/** The lane at `y`, measured from the lanes' top, held to the lanes there are. */
export const laneAt = (y: number, lanes: number) =>
  clamp(Math.floor((y - LANE_TOP) / LANE_H), 0, Math.max(0, lanes - 1));

export type Edge = 'start' | 'end' | 'body';

/** The clip under `tick` on a lane, and which part of it. The ends are the clip's own. */
export function hitClip(
  clips: TimelineClip[],
  tick: number,
  pxPerTick: number,
): { clip: TimelineClip; edge: Edge } | null {
  for (let i = clips.length - 1; i >= 0; i--) {
    const clip = clips[i];
    const end = clip.start + clip.length;
    if (tick < clip.start || tick >= end) continue;
    // A narrow clip keeps its middle half to be moved by.
    const reach = Math.min(EDGE_PX / pxPerTick, clip.length / 4);
    const edge = tick - clip.start <= reach ? 'start' : end - tick <= reach ? 'end' : 'body';
    return { clip, edge };
  }
  return null;
}

/** Which end of the loop region is at `x` on the ruler, if either. */
export function hitLoop(
  timeline: Timeline,
  x: number,
  view: Viewport,
): 'loop-start' | 'loop-end' | null {
  const from = Math.abs(x - xOf(timeline.loop_start, view));
  const to = Math.abs(x - xOf(timeline.loop_end, view));
  if (Math.min(from, to) > EDGE_PX) return null;
  return from < to ? 'loop-start' : 'loop-end';
}

export type Gesture =
  /** Drawing a clip on an empty stretch, from `anchor`. */
  | { kind: 'add'; track: number; anchor: number }
  /** A clip held at `grab`: its middle, or one of its ends. */
  | { kind: Edge; track: number; clip: TimelineClip; grab: number }
  /** Drawing a loop region on the ruler. */
  | { kind: 'loop'; anchor: number }
  | { kind: 'loop-start' }
  | { kind: 'loop-end' };

/** Where the pointer is. */
export interface Point {
  tick: number;
  track: number;
  alt: boolean;
}

export interface Span extends Block {
  track: number;
}

export interface Preview {
  /** The clip as it would be. */
  ghost?: Span & {
    offset: number;
    patternLength: number;
    label: string;
    refused: boolean;
    copy: boolean;
  };
  /** Stretches of clips that would no longer be there. */
  gone: Span[];
  loop?: Block;
}

export interface Dragged {
  preview: Preview;
  /** What to send on release; null when nothing would change or it can't be. */
  edit: ClipEdit | null;
}

/** `a` without what `b` covers: none, one or two stretches. */
function minus(a: Block, b: Block): Block[] {
  if (b.end <= a.start || b.start >= a.end) return [a];
  const out: Block[] = [];
  if (b.start > a.start) out.push({ start: a.start, end: b.start });
  if (b.end < a.end) out.push({ start: b.end, end: a.end });
  return out;
}

/** What a clip put down over `span` takes from the clips of its lane. */
function covered(timeline: Timeline, track: number, span: Block, keep: number | null): Span[] {
  return (timeline.tracks[track]?.clips ?? []).flatMap((c) => {
    const start = Math.max(c.start, span.start);
    const end = Math.min(c.start + c.length, span.end);
    return c.id !== keep && start < end ? [{ track, start, end }] : [];
  });
}

/** The bars touched between two ticks, one at least. */
function sweep(a: number, b: number): Block {
  const start = clamp(barFloor(Math.min(a, b)), 0, SONG_END - BAR_TICKS);
  return { start, end: clamp(barCeil(Math.max(a, b)), start + BAR_TICKS, SONG_END) };
}

export function drag(g: Gesture, at: Point, timeline: Timeline, drums: boolean[]): Dragged {
  if (g.kind === 'loop' || g.kind === 'loop-start' || g.kind === 'loop-end') {
    const { loop_start: from, loop_end: to } = timeline;
    const loop =
      g.kind === 'loop'
        ? sweep(g.anchor, at.tick)
        : g.kind === 'loop-start'
          ? { start: clamp(barRound(at.tick), 0, to - BAR_TICKS), end: to }
          : { start: from, end: clamp(barRound(at.tick), from + BAR_TICKS, SONG_END) };
    const same = loop.start === from && loop.end === to;
    return {
      preview: { gone: [], loop },
      edit: same ? null : { op: 'set_loop', ...loop },
    };
  }

  if (g.kind === 'add') {
    const span = sweep(g.anchor, at.tick);
    return {
      preview: {
        ghost: {
          ...span,
          track: g.track,
          offset: 0,
          patternLength: 0,
          label: '',
          refused: false,
          copy: false,
        },
        gone: covered(timeline, g.track, span, null),
      },
      edit: { op: 'add', track: g.track, start: span.start, length: span.end - span.start },
    };
  }

  const { clip, track: from } = g;
  const pattern = timeline.tracks[from]?.patterns.find((p) => p.id === clip.pattern);
  const patternLength = pattern?.length ?? 0;
  const label = pattern?.label ?? '';
  const end = clip.start + clip.length;
  const moved = at.tick - g.grab;

  if (g.kind === 'body') {
    const track = at.track;
    const copy = at.alt;
    const start = clamp(barRound(clip.start + moved), 0, SONG_END - clip.length);
    const span = { start, end: start + clip.length };
    // A clip goes to another melody track, never to or from drums (guess 13).
    const refused = track !== from && Boolean(drums[from] || drums[track]);
    const same = track === from && start === clip.start;
    const ghost = {
      ...span,
      track,
      offset: clip.offset,
      patternLength,
      // Another track's copy gets that track's next letter, not this one's.
      label: track === from ? label : '',
      refused,
      copy,
    };
    if (refused || same) return { preview: { ghost, gone: [] }, edit: null };
    const keep = !copy && track === from ? clip.id : null;
    const gone = covered(timeline, track, span, keep);
    if (!copy) {
      const left = { start: clip.start, end };
      const under = track === from ? minus(left, span) : [left];
      gone.push(...under.map((b) => ({ ...b, track: from })));
    }
    return {
      preview: { ghost, gone },
      edit: copy
        ? { op: 'duplicate', clip: clip.id, track, start }
        : { op: 'move', clip: clip.id, track, start },
    };
  }

  const span =
    g.kind === 'start'
      ? { start: clamp(barRound(clip.start + moved), 0, end - BAR_TICKS), end }
      : { start: clip.start, end: clamp(barRound(end + moved), clip.start + BAR_TICKS, SONG_END) };
  const same = span.start === clip.start && span.end === end;
  return {
    preview: {
      ghost: {
        ...span,
        track: from,
        // The notes stay where they were in the song.
        offset: patternLength ? mod(clip.offset + span.start - clip.start, patternLength) : 0,
        patternLength,
        label,
        refused: false,
        copy: false,
      },
      gone: [
        ...covered(timeline, from, span, clip.id),
        ...minus({ start: clip.start, end }, span).map((b) => ({ ...b, track: from })),
      ],
    },
    edit: same
      ? null
      : { op: 'resize', clip: clip.id, start: span.start, length: span.end - span.start },
  };
}

/** Whether what a gesture holds is still there, after the timeline was read again. */
export function stillThere(g: Gesture, timeline: Timeline): boolean {
  if ('clip' in g) {
    const now = timeline.tracks[g.track]?.clips.find((c) => c.id === g.clip.id);
    return JSON.stringify(now) === JSON.stringify(g.clip);
  }
  return !('track' in g) || g.track < timeline.tracks.length;
}

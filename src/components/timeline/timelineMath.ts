/**
 * The timeline's arithmetic, pure so it is tested without a DOM. The
 * horizontal axis is ticks, 960 to a quarter; bars and seconds are two ways of
 * labelling it. Everything is 4/4.
 */

import type { Timeline } from '@/audio';

export type Ruler = 'bars' | 'seconds';
export type RepeatStyle = 'blocks' | 'marks';

export const PPQ = 960;
export const BAR_TICKS = 4 * PPQ;
export const TICKS_PER_STEP = PPQ / 4;

export const ticksToSeconds = (ticks: number, bpm: number): number => (ticks * 60) / (bpm * PPQ);
export const secondsToTicks = (seconds: number, bpm: number): number => (seconds * bpm * PPQ) / 60;

// -- what the view spans ------------------------------------------------------------------------

/** The fewest bars in view, so a short song has room after it. */
const MIN_BARS = 8;

/** Where the last clip ends. */
export function songEnd(timeline: Timeline): number {
  let end = 0;
  for (const t of timeline.tracks) {
    for (const c of t.clips) end = Math.max(end, c.start + c.length);
  }
  return end;
}

/**
 * The ticks the whole view holds: the song and its loop region with a quarter
 * again of room, in whole four bars, and never under eight bars.
 */
export function viewLength(timeline: Timeline): number {
  const end = Math.max(songEnd(timeline), timeline.loop_end);
  const bars = Math.ceil((end * 1.25) / (4 * BAR_TICKS)) * 4;
  return Math.max(MIN_BARS, bars) * BAR_TICKS;
}

// -- the viewport -------------------------------------------------------------------------------

/** What part of the song shows: its left edge, and how wide a tick is. */
export interface Viewport {
  start: number;
  pxPerTick: number;
}

/** A beat never gets wider than this. */
export const MAX_PX_PER_TICK = 200 / PPQ;

export const fitViewport = (width: number, length: number): Viewport => ({
  start: 0,
  pxPerTick: length > 0 ? Math.max(1, width) / length : 1,
});

export const xOf = (tick: number, v: Viewport): number => (tick - v.start) * v.pxPerTick;
export const tickAt = (x: number, v: Viewport): number => v.start + x / v.pxPerTick;

/** The zoom kept between fit and the closest, then slid to lie within the view's length. */
export function clampViewport(v: Viewport, width: number, length: number): Viewport {
  const fit = fitViewport(width, length).pxPerTick;
  const pxPerTick = Math.max(fit, Math.min(MAX_PX_PER_TICK, v.pxPerTick));
  const room = Math.max(0, length - width / pxPerTick);
  return { pxPerTick, start: Math.min(room, Math.max(0, v.start)) };
}

/** Scales a tick's width by `factor` (above 1 zooms in) keeping the tick under `anchorX`. */
export function zoomAround(
  v: Viewport,
  factor: number,
  anchorX: number,
  width: number,
  length: number,
): Viewport {
  const anchor = tickAt(anchorX, v);
  const pxPerTick = Math.max(
    fitViewport(width, length).pxPerTick,
    Math.min(MAX_PX_PER_TICK, v.pxPerTick * factor),
  );
  return clampViewport({ pxPerTick, start: anchor - anchorX / pxPerTick }, width, length);
}

export function panBy(v: Viewport, dxPx: number, width: number, length: number): Viewport {
  return clampViewport({ ...v, start: v.start + dxPx / v.pxPerTick }, width, length);
}

/** Where the playhead lands in a new page, as a share of the width from the left. */
const PAGE_MARGIN = 0.1;

/**
 * The view to turn to when the playhead moves from `prev` to `next`, or null
 * to leave it. It pages only when the playhead was on screen and has left it:
 * one already off screen (scrolled away from) is left alone.
 */
export function pageView(
  v: Viewport,
  width: number,
  length: number,
  prev: number,
  next: number,
): Viewport | null {
  const span = width / v.pxPerTick;
  const inView = (t: number) => t >= v.start && t <= v.start + span;
  if (!inView(prev) || inView(next)) return null;
  const paged = clampViewport({ ...v, start: next - span * PAGE_MARGIN }, width, length);
  return paged.start === v.start ? null : paged;
}

// -- the ruler ----------------------------------------------------------------------------------

export interface Mark {
  tick: number;
  label: string;
}

/** The narrowest gap between two labels, in pixels. */
const LABEL_GAP = 80;

/** Bars between labels: a power of two, wide enough that labels don't touch. */
export function barStep(barPx: number): number {
  let step = 1;
  while (step * barPx < LABEL_GAP && step < 1024) step *= 2;
  return step;
}

/** Bar numbers; once a beat is wide enough, beats too (`12.3`). */
export function barMarks(v: Viewport, width: number): Mark[] {
  const barPx = BAR_TICKS * v.pxPerTick;
  const beats = barPx / 4 >= LABEL_GAP;
  const unit = beats ? PPQ : BAR_TICKS * barStep(barPx);
  const out: Mark[] = [];
  const to = v.start + width / v.pxPerTick;
  for (let tick = Math.floor(v.start / unit) * unit; tick <= to; tick += unit) {
    const bar = Math.floor(tick / BAR_TICKS) + 1;
    const beat = (tick % BAR_TICKS) / PPQ + 1;
    out.push({ tick, label: beat === 1 ? String(bar) : `${bar}.${beat}` });
  }
  return out;
}

const SECOND_STEPS = [0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600];

/** `3:07`, or `3:07.4` below a second's step. */
export function formatClock(seconds: number, step = 1): string {
  const decimals = step >= 1 ? 0 : 1;
  const rounded = Math.round(seconds * 10 ** decimals) / 10 ** decimals;
  const m = Math.floor(rounded / 60);
  const s = rounded - m * 60;
  return `${m}:${s < 10 ? '0' : ''}${s.toFixed(decimals)}`;
}

export function secondMarks(v: Viewport, width: number, bpm: number): Mark[] {
  const pxPerSec = secondsToTicks(1, bpm) * v.pxPerTick;
  const step = SECOND_STEPS.find((s) => s * pxPerSec >= LABEL_GAP) ?? 600;
  const from = Math.floor(ticksToSeconds(v.start, bpm) / step);
  const to = ticksToSeconds(v.start + width / v.pxPerTick, bpm) / step;
  const out: Mark[] = [];
  for (let i = from; i <= to; i++) {
    out.push({ tick: secondsToTicks(i * step, bpm), label: formatClock(i * step, step) });
  }
  return out;
}

// -- clips and their repeats --------------------------------------------------------------------

export interface Block {
  start: number;
  end: number;
}

/**
 * A clip cut where its pattern comes round: it plays the pattern from `offset`
 * into it, and a new block starts at each pass.
 */
export function blocks(
  start: number,
  length: number,
  offset: number,
  patternLength: number,
): Block[] {
  const end = start + length;
  if (length <= 0) return [];
  if (patternLength <= 0) return [{ start, end }];
  const out: Block[] = [];
  let at = start;
  let run = patternLength - (((offset % patternLength) + patternLength) % patternLength);
  while (at < end) {
    const next = Math.min(end, at + run);
    out.push({ start: at, end: next });
    at = next;
    run = patternLength;
  }
  return out;
}

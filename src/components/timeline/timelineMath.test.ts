import { describe, expect, it } from 'vitest';
import type { Timeline } from '@/audio';
import {
  BAR_TICKS,
  barMarks,
  barStep,
  blocks,
  clampViewport,
  fitViewport,
  formatClock,
  MAX_PX_PER_TICK,
  pageView,
  panBy,
  secondMarks,
  secondsToTicks,
  songEnd,
  tickAt,
  ticksToSeconds,
  viewLength,
  xOf,
  zoomAround,
} from './timelineMath';

const B = BAR_TICKS;
const clip = (start: number, length: number) => ({
  id: start,
  pattern: 1,
  start,
  length,
  offset: 0,
});
const song = (loop_end: number, ...ends: number[]): Timeline => ({
  loop_start: 0,
  loop_end,
  selected: null,
  tracks: ends.map((e) => ({ preview: false, patterns: [], clips: [clip(0, e)] })),
});

describe('the song and what the view holds', () => {
  it('ends where the last clip does', () => {
    expect(songEnd(song(B, B, 5 * B, 2 * B))).toBe(5 * B);
    expect(songEnd(song(B))).toBe(0);
  });

  it('holds eight bars at least, and room past a longer song in whole fours', () => {
    expect(viewLength(song(B, B))).toBe(8 * B);
    expect(viewLength(song(B, 24 * B))).toBe(32 * B);
    expect(viewLength(song(40 * B, 4 * B))).toBe(52 * B);
  });
});

describe('the viewport', () => {
  const fit = fitViewport(800, 8 * B);

  it('fits the whole length across the width', () => {
    expect(xOf(8 * B, fit)).toBeCloseTo(800);
    expect(tickAt(400, fit)).toBeCloseTo(4 * B);
  });

  it('zooms about the pointer, and never past fit or the closest', () => {
    const z = zoomAround(fit, 4, 400, 800, 8 * B);
    expect(tickAt(400, z)).toBeCloseTo(4 * B);
    expect(zoomAround(fit, 0.1, 0, 800, 8 * B)).toEqual(fit);
    expect(zoomAround(fit, 1e6, 0, 800, 8 * B).pxPerTick).toBeCloseTo(MAX_PX_PER_TICK);
  });

  it('pans within the length', () => {
    const z = zoomAround(fit, 2, 0, 800, 8 * B);
    expect(panBy(z, -100, 800, 8 * B).start).toBe(0);
    expect(panBy(z, 1e6, 800, 8 * B).start).toBeCloseTo(4 * B);
    expect(clampViewport({ start: B, pxPerTick: fit.pxPerTick }, 800, 8 * B).start).toBe(0);
  });

  it('pages with a playhead that leaves it, and leaves one scrolled away from', () => {
    const z = zoomAround(fit, 4, 0, 800, 8 * B);
    expect(pageView(z, 800, 8 * B, B, 2.5 * B)?.start).toBeCloseTo(2.3 * B);
    expect(pageView(z, 800, 8 * B, B, 1.5 * B)).toBeNull();
    expect(pageView(z, 800, 8 * B, 5 * B, 6 * B)).toBeNull();
  });
});

describe('the ruler', () => {
  it('labels as many bars as fit', () => {
    expect(barStep(100)).toBe(1);
    expect(barStep(25)).toBe(4);
    expect(barMarks(fitViewport(800, 32 * B), 800).map((m) => m.label)).toEqual([
      '1',
      '5',
      '9',
      '13',
      '17',
      '21',
      '25',
      '29',
      '33',
    ]);
  });

  it('labels beats when a beat is wide', () => {
    const labels = barMarks(fitViewport(800, 2 * B), 800).map((m) => m.label);
    expect(labels.slice(0, 5)).toEqual(['1', '1.2', '1.3', '1.4', '2']);
  });

  it('labels seconds at the tempo', () => {
    expect(ticksToSeconds(B, 120)).toBe(2);
    expect(secondsToTicks(2, 120)).toBe(B);
    const marks = secondMarks(fitViewport(800, 8 * B), 800, 120);
    expect(marks.slice(0, 3).map((m) => m.label)).toEqual(['0:00', '0:02', '0:04']);
    expect(marks[1].tick).toBeCloseTo(B);
    expect(formatClock(63.5, 0.5)).toBe('1:03.5');
  });
});

describe('a clip cut where its pattern comes round', () => {
  it('has a block a pass, the first and last maybe partial', () => {
    expect(blocks(B, 2 * B, B / 2, B)).toEqual([
      { start: B, end: B * 1.5 },
      { start: B * 1.5, end: B * 2.5 },
      { start: B * 2.5, end: B * 3 },
    ]);
  });

  it('is one block when it is no longer than its pattern, or has none', () => {
    expect(blocks(0, B, 0, B)).toEqual([{ start: 0, end: B }]);
    expect(blocks(0, 3 * B, 0, 0)).toEqual([{ start: 0, end: 3 * B }]);
  });
});

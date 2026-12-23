/**
 * The roll's arithmetic (epic 64, story k): pitch up, ticks across, and what a
 * drag would leave. Rust makes the edit and has the last word on it
 * (`notes.rs`); these are the same rules, for what is shown under the hand.
 */

import type { NoteEdit, RollNote } from '@/audio';
import { PPQ, TICKS_PER_STEP } from './timelineMath';

/** The pitches the roll holds, semitones each side of the sample. */
export const PITCH_RANGE = 24;
export const ROWS = 2 * PITCH_RANGE + 1;
export const ROW = 14;
/** The shortest a free note can be. `FREE_MIN` in Rust. */
const FREE_MIN = TICKS_PER_STEP / 8;

export const yOf = (pitch: number) => (PITCH_RANGE - pitch) * ROW;
export const pitchAt = (y: number) =>
  Math.max(-PITCH_RANGE, Math.min(PITCH_RANGE, PITCH_RANGE - Math.floor(y / ROW)));

/** The ticks a note is drawn over: one with no length of its own takes its step. */
export const heldFor = (n: { length: number }) => n.length || TICKS_PER_STEP;

/**
 * Where each note stops sounding because a later one starts, for those that
 * have one: a track plays one note at a time. `notes` are in start order.
 */
export function cutAt(notes: RollNote[]): Map<number, number> {
  const cuts = new Map<number, number>();
  let next: number | null = null;
  for (let i = notes.length - 1; i >= 0; i--) {
    const n = notes[i];
    if (i + 1 < notes.length && notes[i + 1].start > n.start) next = notes[i + 1].start;
    if (next !== null && next < n.start + heldFor(n)) cuts.set(n.id, next);
  }
  return cuts;
}

const snap = (tick: number) => Math.round(tick / TICKS_PER_STEP) * TICKS_PER_STEP;

export type Gesture =
  | { kind: 'move' | 'resize'; note: RollNote; tick: number; pitch: number }
  | { kind: 'add'; tick: number; pitch: number };

/** Where a dragged note is, and the edit letting go makes, or none. */
export interface Preview {
  start: number;
  length: number;
  pitch: number;
  edit: NoteEdit | null;
}

/**
 * The gesture begun at `from`, with the pointer now over `tick` and `pitch`,
 * in a pattern `length` ticks long.
 */
export function previewOf(
  from: Gesture,
  tick: number,
  pitch: number,
  length: number,
  free: boolean,
): Preview {
  const last = length - 1;
  const place = (t: number) =>
    free
      ? Math.max(0, Math.min(last, Math.round(t)))
      : Math.max(0, Math.min(Math.floor(last / TICKS_PER_STEP) * TICKS_PER_STEP, snap(t)));
  const dt = tick - from.tick;
  // Less than half a step sideways leaves a time as it was, off the grid or on it.
  const still = free ? Math.round(dt) === 0 : Math.abs(dt) < TICKS_PER_STEP / 2;

  if (from.kind === 'add') {
    const start = place(free ? from.tick : Math.floor(from.tick / TICKS_PER_STEP) * TICKS_PER_STEP);
    const end = free ? Math.round(tick) : Math.ceil(tick / TICKS_PER_STEP) * TICKS_PER_STEP;
    // Not dragged out past its step, it is one step long.
    const dragged = tick - from.tick > (free ? FREE_MIN : 0) ? end - start : 0;
    const held = Math.max(free && dragged > 0 ? FREE_MIN : TICKS_PER_STEP, dragged);
    return {
      start,
      length: held,
      pitch: from.pitch,
      edit: { op: 'add', start, length: held, pitch: from.pitch, free },
    };
  }

  const n = from.note;
  if (from.kind === 'resize') {
    let held = n.length;
    if (!still) {
      const end = n.start + heldFor(n) + dt;
      const next = (Math.floor(n.start / TICKS_PER_STEP) + 1) * TICKS_PER_STEP;
      held = free
        ? Math.max(FREE_MIN, Math.round(end) - n.start)
        : Math.max(next, snap(end)) - n.start;
    }
    return {
      start: n.start,
      length: held,
      pitch: n.pitch,
      edit: held === n.length ? null : { op: 'resize', note: n.id, length: held, free },
    };
  }

  const start = still ? n.start : place(n.start + dt);
  const to = Math.max(-PITCH_RANGE, Math.min(PITCH_RANGE, n.pitch + pitch - from.pitch));
  return {
    start,
    length: n.length,
    pitch: to,
    edit:
      start === n.start && to === n.pitch
        ? null
        : { op: 'move', note: n.id, start, pitch: to, free },
  };
}

/** The furthest in: a bar across the width, or two hundred pixels a beat if that is closer. */
export const rollMaxZoom = (width: number) => Math.max(width / (4 * PPQ), 400 / PPQ);

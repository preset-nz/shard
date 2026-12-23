/**
 * A pattern's notes as one path (epic 64, story j): ticks across, 0 to 100
 * down the clip. One path whatever it holds, so a pattern of 65,536 events is
 * one element, drawn once and shown again by every pass of every clip.
 */

import type { PatternNotes } from '@/audio';
import { TICKS_PER_STEP } from './timelineMath';

/** Where the notes sit in the clip's height: under its name. */
const TOP = 30;
const HEIGHT = 64;
/** The fewest semitones the height stands for, so two notes a step apart stay close. */
const MIN_ROWS = 8;
/** The fewest drum rows the height is shared between. */
const MIN_LANES = 4;

const round = (v: number) => Math.round(v * 10) / 10;

/** A melody pattern's notes as lines by pitch; a kit's hits as ticks by lane. */
export function notesPath({ drums, lanes, length, notes }: PatternNotes): string {
  let d = '';
  if (drums) {
    const row = (HEIGHT + 4) / Math.max(MIN_LANES, lanes);
    for (const [start, , , lane] of notes) {
      d += `M${start} ${round(TOP - 2 + lane * row)}v${round(row * 0.75)}`;
    }
    return d;
  }
  let lo = 127;
  let hi = -128;
  for (const [, , pitch] of notes) {
    lo = Math.min(lo, pitch);
    hi = Math.max(hi, pitch);
  }
  const rows = Math.max(MIN_ROWS, hi - lo + 1);
  const top = hi + (rows - (hi - lo + 1)) / 2;
  for (const [start, held, pitch] of notes) {
    // A note with no length of its own is drawn as its step.
    const span = held || TICKS_PER_STEP;
    // A little short, so two notes in a row read as two.
    const end = Math.min(
      length,
      start + Math.max(span - 0.35 * TICKS_PER_STEP, TICKS_PER_STEP / 2),
    );
    d += `M${start} ${round(TOP + ((top - pitch + 0.5) / rows) * HEIGHT)}H${Math.round(end)}`;
  }
  return d;
}

/** Sixteenths in a bar, and the longest a pattern runs: `LENGTH_MAX` in Rust. */
const BAR = 16;
const BARS_MAX = 256;

/** A pattern's length as the editor's heading says it: "4 steps", "1 bar", "8 bars". */
export function lengthLabel(steps: number): string {
  if (steps % BAR !== 0) return `${steps} steps`;
  return steps === BAR ? '1 bar' : `${steps / BAR} bars`;
}

/**
 * What was typed, in sixteenths: a number is bars, "4 steps" and "8 steps"
 * the short ones. Null for anything else.
 */
export function parseLength(text: string): number | null {
  const found = /^\s*(\d+)\s*(bars?|steps?)?\s*$/i.exec(text);
  if (!found) return null;
  const n = Number(found[1]);
  if (n < 1) return null;
  if (found[2]?.toLowerCase().startsWith('step')) {
    return n === 4 || n === 8 || (n % BAR === 0 && n <= BARS_MAX * BAR) ? n : null;
  }
  return Math.min(n, BARS_MAX) * BAR;
}

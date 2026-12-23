// @vitest-environment happy-dom
import { act, createRef } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { NoteEdit, RollNotes } from '@/audio';
import { PatternRoll, type RollHandle } from './PatternRoll';
import { createPlayhead } from './playhead';
import { cutAt, yOf } from './rollMath';

const sent: { pattern: number; edit: NoteEdit }[] = [];
let notes: RollNotes;
let refuse = false;
vi.mock('@/audio', () => ({
  rollNotes: () => Promise.resolve(notes),
  editNotes: (pattern: number, edit: NoteEdit) => {
    sent.push({ pattern, edit });
    return refuse ? Promise.reject('that note is no longer in the pattern') : Promise.resolve(null);
  },
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const note = (id: number, start: number, length = 960, pitch = 0) => ({
  id,
  start,
  length,
  pitch,
  velocity: 127,
});
/** A bar across 3840 px: a tick a pixel. */
const WIDTH = 3840;

let host: HTMLDivElement;
let root: Root;
const errors: string[] = [];
beforeEach(() => {
  sent.length = 0;
  errors.length = 0;
  refuse = false;
  notes = { length: 3840, notes: [note(1, 0), note(2, 1920, 0, 3)] };
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const playhead = createPlayhead();
const handle = createRef<RollHandle>();
const focus = vi.fn();
const render = () =>
  act(async () =>
    root.render(
      <PatternRoll
        ref={handle}
        pattern={7}
        version={0}
        clips={[{ id: 1, pattern: 7, start: 3840, length: 7680, offset: 0 }]}
        playhead={playhead}
        root={36}
        onEdited={() => {}}
        onError={(m) => errors.push(m)}
        onFocusChange={focus}
        initialWidth={WIDTH}
      />,
    ),
  );

const $ = (s: string) => host.querySelector<HTMLElement>(s);
const roll = () => $('[data-roll]') as HTMLElement;
const row = (pitch: number) => yOf(pitch) + 7;
const pointer = (type: string, x: number, pitch: number, more: PointerEventInit = {}) =>
  new PointerEvent(type, {
    bubbles: true,
    button: 0,
    pointerId: 1,
    clientX: x,
    clientY: row(pitch),
    ...more,
  });
/** A press on the grid (or a note) at `from`, dragged to `to` and let go. */
async function drag(
  on: string,
  from: [number, number],
  to: [number, number] = from,
  more: PointerEventInit = {},
) {
  act(() => {
    $(on)?.dispatchEvent(pointer('pointerdown', ...from, more));
  });
  if (to !== from) act(() => void window.dispatchEvent(pointer('pointermove', ...to, more)));
  await act(async () => void window.dispatchEvent(pointer('pointerup', ...to, more)));
}
async function key(k: string, more: KeyboardEventInit = {}) {
  const e = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...more });
  await act(async () => void roll().dispatchEvent(e));
  return e;
}

describe('the roll', () => {
  it('sends one edit for each gesture, on release', async () => {
    await render();
    // A click on empty space adds a step's note.
    await drag('[data-grid]', [1000, 5]);
    // A drag from empty draws its length.
    await drag('[data-grid]', [2900, -2], [3500, -2]);
    // A note dragged, then stretched by its end.
    await drag('[data-note="1"]', [100, 0], [580, 2]);
    await drag('[data-note="1"]', [958, 0], [1438, 0]);
    // Cmd held, neither snaps.
    await drag('[data-note="1"]', [100, 0], [200, 0], { metaKey: true });
    expect(sent.map((s) => s.edit)).toEqual([
      { op: 'add', start: 960, length: 240, pitch: 5, free: false },
      { op: 'add', start: 2880, length: 720, pitch: -2, free: false },
      { op: 'move', note: 1, start: 480, pitch: 2, free: false },
      { op: 'resize', note: 1, length: 1440, free: false },
      { op: 'move', note: 1, start: 100, pitch: 0, free: true },
    ]);
    expect(sent.every((s) => s.pattern === 7)).toBe(true);
  });

  it('only selects on a click on a note, and sends nothing back where it started', async () => {
    await render();
    await drag('[data-note="1"]', [100, 0]);
    expect($('[data-note="1"]')?.dataset.selected).toBe('true');
    await drag('[data-note="1"]', [100, 0], [150, 0]);
    expect(sent).toEqual([]);
  });

  it('cancels a drag on Escape, then clears the note, and only then lets it by', async () => {
    await render();
    const seen: string[] = [];
    const listen = (e: KeyboardEvent) => seen.push(e.key);
    window.addEventListener('keydown', listen);
    act(() => {
      $('[data-note="1"]')?.dispatchEvent(pointer('pointerdown', 100, 0));
    });
    act(() => void window.dispatchEvent(pointer('pointermove', 900, 0)));
    expect($('[data-ghost]')).not.toBeNull();
    await key('Escape');
    expect($('[data-ghost]')).toBeNull();
    await act(async () => void window.dispatchEvent(pointer('pointerup', 900, 0)));
    await key('Escape');
    expect($('[data-selected]')).toBeNull();
    expect(seen).toEqual([]);
    await key('Escape');
    expect(seen).toEqual(['Escape']);
    expect(sent).toEqual([]);
    window.removeEventListener('keydown', listen);
  });

  it('deletes and moves the selected note by key, and keeps the key to itself', async () => {
    await render();
    await drag('[data-note="2"]', [1950, 3]);
    expect(focus).toHaveBeenLastCalledWith('note');
    for (const k of ['ArrowUp', 'ArrowLeft', 'Delete']) {
      expect((await key(k)).defaultPrevented).toBe(true);
      // The edit's answer selects nothing here: pick it again.
      await drag('[data-note="2"]', [1950, 3]);
    }
    await key('ArrowDown', { shiftKey: true });
    await act(async () => handle.current?.deleteNote());
    expect(sent.map((s) => s.edit)).toEqual([
      { op: 'move', note: 2, start: 1920, pitch: 4 },
      { op: 'move', note: 2, start: 1680, pitch: 3 },
      { op: 'delete', note: 2 },
      { op: 'move', note: 2, start: 1920, pitch: -9 },
    ]);
  });

  it('leaves Delete and the arrows alone with no note selected', async () => {
    await render();
    act(() => roll().focus());
    expect(focus).toHaveBeenLastCalledWith('empty');
    expect((await key('Delete')).defaultPrevented).toBe(false);
    expect((await key('ArrowUp')).defaultPrevented).toBe(false);
    expect(sent).toEqual([]);
  });

  it('says so when Rust refuses, and reads the notes again', async () => {
    await render();
    refuse = true;
    notes = { length: 3840, notes: [note(2, 1920)] };
    await drag('[data-note="1"]', [100, 0], [900, 0]);
    expect(errors).toEqual(['that note is no longer in the pattern']);
    expect($('[data-note="1"]')).toBeNull();
    expect($('[data-ghost]')).toBeNull();
  });

  it('marks what a later note takes over, and shows the playhead where it sounds', async () => {
    notes = { length: 7680, notes: [note(1, 0, 5280), note(2, 100, 0, 3), note(3, 610, 0, 4)] };
    expect([...cutAt(notes.notes)]).toEqual([[1, 100]]);
    await render();
    expect($('[data-note="1"]')?.style.width).toBe(`${5280 / 2 - 1}px`);
    expect($('[data-note="1"] [data-cut]')).not.toBeNull();
    expect($('[data-playhead]')).toBeNull();
    // The clip starts at bar 2 and plays the pattern from its start.
    act(() => playhead.set(3840 + 960));
    expect($('[data-playhead]')?.style.left).toBe('480px');
  });

  it('draws a note that rings past the pattern whole, and adds none out there', async () => {
    notes = { length: 3840, notes: [note(1, 0, 5280)] };
    await render();
    // 5,280 ticks on to the next beat, across 3,840 px.
    const px = WIDTH / 5760;
    expect($('[data-note="1"]')?.style.width).toBe(`${5280 * px - 1}px`);
    expect($('[data-past-end]')?.style.left).toBe(`${3840 * px}px`);
    await drag('[data-grid]', [3700, 5]);
    expect(sent).toEqual([]);
  });

  it('draws only what is in view of 2,000 notes in 48 bars', async () => {
    notes = {
      length: 48 * 3840,
      notes: Array.from({ length: 2000 }, (_, i) => note(i, i * 92, 80)),
    };
    await render();
    const drawn = host.querySelectorAll('[data-note]').length;
    // It opens on four bars, and draws a screen either side.
    expect(drawn).toBeGreaterThan(160);
    expect(drawn).toBeLessThan(2000 / 4);
    // All in view, all drawn.
    await act(async () => handle.current?.fit());
    expect(host.querySelectorAll('[data-note]').length).toBe(2000);
  });
});

// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Timeline, TimelineTrack } from '@/audio';
import { editTargets, selectedClip } from './clipCommands';
import { drag, hitClip, laneAt } from './gestures';
import { createPlayhead } from './playhead';
import type { LaneActions } from './TimelineLane';
import { TimelineView } from './TimelineView';
import { BAR_TICKS as B } from './timelineMath';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const clipOf = (id: number, start: number, length: number) => ({
  id,
  pattern: 1,
  start,
  length,
  offset: 0,
});
const track = (...clips: TimelineTrack['clips']): TimelineTrack => ({
  preview: false,
  patterns: [{ id: 1, label: 'A', length: B, rev: 0 }],
  clips,
});
// A clip at bars 2 and 3 on track 1, one at bar 5 too; tracks 2 (melody) and 3 (drums) empty.
const song: Timeline = {
  loop_start: 0,
  loop_end: 4 * B,
  selected: null,
  tracks: [track(clipOf(1, B, 2 * B), clipOf(2, 4 * B, B)), track(), track()],
};
const drums = [false, false, true];

describe('the arithmetic of a drag', () => {
  it('finds the lane, and a clip with its ends', () => {
    expect([laneAt(0, 3), laneAt(4 + 24 + 1, 3), laneAt(999, 3)]).toEqual([0, 1, 2]);
    const px = 100 / B;
    const at = (bars: number) => hitClip(song.tracks[0].clips, bars * B, px)?.edge;
    expect([at(1.02), at(2), at(2.98), at(3.5)]).toEqual(['start', 'body', 'end', undefined]);
    // A narrow clip keeps its middle half.
    expect(hitClip(song.tracks[0].clips, 4.5 * B, 8 / B)?.edge).toBe('body');
  });

  const held = (kind: 'start' | 'end' | 'body') => ({
    kind,
    track: 0,
    clip: song.tracks[0].clips[0],
    grab: 2 * B,
  });
  const point = (bars: number, on = 0, alt = false) => ({ tick: bars * B, track: on, alt });

  it('snaps a move to bars and veils what it covers and leaves', () => {
    const d = drag(held('body'), point(4.3), song, drums);
    expect(d.edit).toEqual({ op: 'move', clip: 1, track: 0, start: 3 * B });
    expect(d.preview.gone).toEqual([
      { track: 0, start: 4 * B, end: 5 * B },
      { track: 0, start: B, end: 3 * B },
    ]);
    expect(drag(held('body'), point(2.3), song, drums).edit).toBeNull();
  });

  it('refuses drums, and copies a linked clip with Option', () => {
    const no = drag(held('body'), point(2, 2), song, drums);
    expect([no.edit, no.preview.ghost?.refused, no.preview.gone]).toEqual([null, true, []]);
    const copy = drag(held('body'), point(3, 0, true), song, drums);
    expect(copy.edit).toEqual({ op: 'duplicate', clip: 1, track: 0, start: 2 * B });
    // Overlapping itself, the original loses what the copy lands on.
    expect(copy.preview.gone).toEqual([{ track: 0, start: 2 * B, end: 3 * B }]);
  });

  it('resizes an end, a bar at least, keeping the notes in place', () => {
    const left = drag(held('start'), point(9), song, drums);
    expect(left.edit).toEqual({ op: 'resize', clip: 1, start: 2 * B, length: B });
    const right = drag(held('end'), point(4), song, drums);
    expect(right.edit).toEqual({ op: 'resize', clip: 1, start: B, length: 4 * B });
    expect(right.preview.gone).toEqual([{ track: 0, start: 4 * B, end: 5 * B }]);
  });
});

let host: HTMLDivElement;
let root: Root;
const onEdit = vi.fn();
const onSeek = vi.fn();
const actions: LaneActions = {
  onSelectClip: vi.fn(),
  onSelectTrack: vi.fn(),
  onMute: vi.fn(),
  onSolo: vi.fn(),
  onPreview: vi.fn(),
};
const playhead = createPlayhead();
const draw = (timeline: Timeline) =>
  act(() =>
    root.render(
      <TimelineView
        timeline={timeline}
        names={['One', 'Two', 'Drums']}
        drums={drums}
        bpm={120}
        selectedTrack={0}
        mix={[]}
        ruler="bars"
        repeats="blocks"
        onRuler={() => {}}
        playhead={playhead}
        actions={actions}
        onEdit={onEdit}
        onSeek={onSeek}
        // 8 bars fit, so a bar is 100 px.
        initialWidth={800}
      />,
    ),
  );
beforeEach(() => {
  vi.clearAllMocks();
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  draw(song);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const q = (s: string) => host.querySelector(s) as HTMLElement;
const lanes = () => q('[data-lanes]');
const ruler = () => q('[data-ruler]');
const y = (lane: number) => 4 + 24 * lane + 12;
const pointer = (el: EventTarget, type: string, x: number, at: number, alt = false) =>
  act(() => {
    el.dispatchEvent(
      new PointerEvent(type, {
        bubbles: true,
        pointerId: 1,
        button: 0,
        buttons: type === 'pointerup' ? 0 : 1,
        clientX: x,
        clientY: at,
        altKey: alt,
      }),
    );
  });
const dragOn = (el: HTMLElement, from: [number, number], to: [number, number], alt = false) => {
  pointer(el, 'pointerdown', ...from, alt);
  pointer(el, 'pointermove', ...to, alt);
  pointer(el, 'pointerup', ...to, alt);
};

describe('the gestures on the timeline', () => {
  it('draws, moves, copies and resizes with one edit each', () => {
    const cases: [[number, number], [number, number], boolean, object][] = [
      [[20, y(1)], [260, y(1)], false, { op: 'add', track: 1, start: 0, length: 3 * B }],
      [[200, y(0)], [300, y(0)], false, { op: 'move', clip: 1, track: 0, start: 2 * B }],
      [[200, y(0)], [200, y(1)], false, { op: 'move', clip: 1, track: 1, start: B }],
      [[200, y(0)], [600, y(0)], true, { op: 'duplicate', clip: 1, track: 0, start: 5 * B }],
      [[298, y(0)], [398, y(0)], false, { op: 'resize', clip: 1, start: B, length: 3 * B }],
      [[102, y(0)], [202, y(0)], false, { op: 'resize', clip: 1, start: 2 * B, length: B }],
    ];
    for (const [from, to, alt, edit] of cases) {
      onEdit.mockClear();
      dragOn(lanes(), from, to, alt);
      expect(onEdit.mock.calls).toEqual([[edit]]);
      expect(q('[data-ghost]')).toBeNull();
    }
  });

  it('sends nothing for a refused drop, Escape, or a clip gone underneath', () => {
    dragOn(lanes(), [200, y(0)], [200, y(2)]);
    pointer(lanes(), 'pointerdown', 200, y(0));
    pointer(lanes(), 'pointermove', 300, y(0));
    expect(q('[data-ghost]')).not.toBeNull();
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    expect(q('[data-ghost]')).toBeNull();
    pointer(lanes(), 'pointerup', 300, y(0));
    pointer(lanes(), 'pointerdown', 200, y(0));
    pointer(lanes(), 'pointermove', 300, y(0));
    draw({ ...song, tracks: [track(clipOf(9, B, 2 * B)), track(), track()] });
    expect(q('[data-ghost]')).toBeNull();
    pointer(lanes(), 'pointerup', 300, y(0));
    expect(onEdit).not.toHaveBeenCalled();
  });

  it('leaves a press within 3 px a click, and swallows the click after a drag', () => {
    const clip = q('[data-clip="1"]');
    dragOn(clip, [200, y(0)], [203, y(0)]);
    act(() => clip.click());
    expect(onEdit).not.toHaveBeenCalled();
    expect(actions.onSelectClip).toHaveBeenCalledWith(1);
    vi.clearAllMocks();
    dragOn(clip, [200, y(0)], [300, y(0)]);
    act(() => clip.click());
    expect(actions.onSelectClip).not.toHaveBeenCalled();
    expect(onEdit).toHaveBeenCalledTimes(1);
  });

  it('adds one bar on a double-click of empty lane only', () => {
    const dbl = (x: number, at: number) =>
      act(() => {
        lanes().dispatchEvent(
          new MouseEvent('dblclick', { bubbles: true, clientX: x, clientY: at }),
        );
      });
    dbl(200, y(0));
    expect(onEdit).not.toHaveBeenCalled();
    dbl(650, y(1));
    expect(onEdit.mock.calls).toEqual([[{ op: 'add', track: 1, start: 6 * B, length: B }]]);
  });

  it('seeks on a ruler click, and sets the loop by a drag or an end', () => {
    dragOn(ruler(), [250, 8], [250, 8]);
    expect(onSeek.mock.calls).toEqual([[2 * B]]);
    expect(onEdit).not.toHaveBeenCalled();
    const loop = (from: number, to: number, start: number, end: number) => {
      onEdit.mockClear();
      dragOn(ruler(), [from, 8], [to, 8]);
      expect(onEdit.mock.calls).toEqual([[{ op: 'set_loop', start: start * B, end: end * B }]]);
    };
    loop(150, 320, 1, 4);
    loop(401, 600, 0, 6);
    loop(2, 210, 2, 4);
    expect(onSeek).toHaveBeenCalledTimes(1);
  });
});

describe('who Delete and Duplicate act on', () => {
  const base = {
    trackView: true,
    typing: false,
    timelineFocused: true,
    clip: selectedClip({ ...song, selected: 2 }),
    patch: false,
    other: true,
  };
  it('greys by what is selected', () => {
    expect(editTargets(base)).toMatchObject({ duplicate: 'clip', remove: 'clip', onClip: true });
    // Focus elsewhere, or a field: Delete stays with what had it.
    for (const s of [{ timelineFocused: false }, { typing: true }]) {
      expect(editTargets({ ...base, ...s })).toMatchObject({ duplicate: null, remove: 'other' });
    }
    expect(editTargets({ ...base, clip: null, other: false })).toEqual({
      duplicate: null,
      remove: null,
      addClip: true,
      onClip: false,
    });
    expect(editTargets({ ...base, trackView: false, patch: true })).toEqual({
      duplicate: 'patch',
      remove: 'other',
      addClip: false,
      onClip: false,
    });
  });
  it('gives Delete to the note while the roll has the focus, and to nothing else', () => {
    const inRoll = { ...base, timelineFocused: false };
    expect(editTargets({ ...inRoll, roll: 'note' }).remove).toBe('note');
    expect(editTargets({ ...inRoll, roll: 'empty' }).remove).toBeNull();
  });
});

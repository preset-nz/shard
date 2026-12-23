// @vitest-environment happy-dom
import { act, type ComponentProps } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Timeline, TimelineTrack, Track } from '@/audio';
import { PatternEditor } from './PatternEditor';
import { lengthLabel, parseLength } from './patternLength';
import { StepStrip } from './StepStrip';
import { clipsUsing, editorClipOf } from './timeline/clipCommands';

vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => {}) }));
// A kit's pattern: a hit on a step, one nudged, one halfway between two.
vi.mock('@tauri-apps/api/core', () => ({
  invoke: () =>
    Promise.resolve({
      drums: true,
      lanes: 1,
      length: 3840,
      notes: [
        [0, 0, 0, 0],
        [270, 0, 0, 0],
        [1300, 0, 0, 0],
      ],
    }),
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const clipOf = (id: number, pattern: number) => ({
  id,
  pattern,
  start: 0,
  length: 3840,
  offset: 0,
});
const lane: TimelineTrack = {
  preview: false,
  patterns: [
    { id: 1, label: 'A', length: 3840, rev: 0 },
    { id: 2, label: 'Chorus', length: 30720, rev: 0 },
  ],
  clips: [clipOf(10, 1), clipOf(11, 1), clipOf(12, 2), clipOf(13, 1)],
};

const trackOf = (change: Partial<Track>): Track =>
  ({
    drums: null,
    duck: { by: null, depth: 0.75, release: 200, key_only: false },
    gain: 1,
    label: 'Bass',
    length: 16,
    first: 0,
    patch: null,
    pattern: 1,
    steps: Array.from({ length: 64 }, () => ({
      on: false,
      pitch: 0,
      velocity: 127,
      nudge: 0,
      hold: 0,
    })),
    ...change,
  }) as Track;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const onPage = vi.fn();
function render(clip: number, track: Track) {
  const props: Omit<ComponentProps<typeof PatternEditor>, 'children'> = {
    name: 'Bass',
    drums: false,
    track,
    timeline: lane,
    clip: lane.clips.find((c) => c.id === clip) ?? lane.clips[0],
    patches: [],
    onPlays: vi.fn(),
    onEdit: vi.fn(),
    onLength: vi.fn(),
    onPage,
    collapsed: false,
    onCollapsed: vi.fn(),
  };
  act(() =>
    root.render(
      <PatternEditor {...props}>
        <StepStrip
          tracker={{ tempo: 120, swing: 0, tracks: [track] }}
          index={0}
          step={-1}
          root={null}
          materials={[]}
          onLanePlays={vi.fn()}
          onChange={vi.fn()}
          onEdit={vi.fn()}
          onPage={onPage}
          lanes={{
            selected: null,
            renaming: false,
            onSelect: vi.fn(),
            onRenameStart: vi.fn(),
            onRename: vi.fn(),
            onRemove: vi.fn(),
          }}
        />
      </PatternEditor>,
    ),
  );
}

const button = (name: string) =>
  [...host.querySelectorAll('button')].find(
    (b) => (b.getAttribute('aria-label') ?? b.textContent) === name,
  );
const length = () => host.querySelector<HTMLInputElement>('[aria-label="Length"]')?.value;
const steps = () => host.querySelectorAll('[data-row="steps"]');

describe('the editor under the song', () => {
  it('says how many clips a linked pattern has, and offers Make Unique', () => {
    render(10, trackOf({}));
    expect(host.textContent).toContain('Pattern A');
    expect(host.textContent).toContain('3 clips');
    expect(length()).toBe('1 bar');
    expect(button('Make Unique')?.disabled).toBe(false);
    expect(steps()).toHaveLength(16);
  });

  it('says nothing of clips when the pattern has one, and greys Make Unique', () => {
    render(12, trackOf({ pattern: 2, length: 32 }));
    expect(host.textContent).toContain('Chorus');
    expect(host.textContent).not.toContain('clips');
    expect(button('Make Unique')?.disabled).toBe(true);
    expect(button('Later bars')).toBeUndefined();
  });

  it('shows a long pattern four bars at a time, named from its start', () => {
    render(12, trackOf({ pattern: 2, length: 128, first: 64 }));
    expect(length()).toBe('8 bars');
    expect(host.textContent).toContain('Bars 5–8');
    expect(steps()).toHaveLength(64);
    expect(steps()[0].getAttribute('aria-label')).toBe('Step 65');
    expect(button('Later bars')?.disabled).toBe(true);
    act(() => button('Earlier bars')?.click());
    expect(onPage).toHaveBeenCalledWith(0);
  });

  it('has no clip to show with nothing selected, or one on another track', () => {
    const timeline: Timeline = { loop_start: 0, loop_end: 3840, selected: null, tracks: [lane] };
    expect(editorClipOf(timeline, 0)).toBeNull();
    expect(editorClipOf({ ...timeline, selected: 12 }, 1)).toBeNull();
    expect(editorClipOf({ ...timeline, selected: 12 }, 0)?.id).toBe(12);
  });

  it('has Steps and Roll on a melody pattern', () => {
    render(10, trackOf({}));
    expect(button('Steps')?.getAttribute('aria-pressed')).toBe('true');
    expect(button('Roll')?.getAttribute('aria-pressed')).toBe('false');
  });

  it('marks a hit between the steps, and not one a step shows', async () => {
    const drums = {
      on: true,
      tune: 0,
      decay: 0,
      lanes: [{ label: 'Kick', kind: 'kick', material: null, hits: [127, 127] }],
    } as unknown as Track['drums'];
    await act(async () => render(10, trackOf({ drums })));
    const marks = [...host.querySelectorAll<HTMLElement>('[data-off-grid]')];
    expect(marks.map((m) => m.dataset.offGrid)).toEqual(['1300']);
    // In the sixth step's cell, five twelfths along it.
    expect(marks[0].closest('button')?.getAttribute('aria-label')).toBe('Kick, step 6');
    expect(Number.parseFloat(marks[0].style.left)).toBeCloseTo((100 / 240) * 100);
  });

  it('counts the clips of one pattern only', () => {
    expect(clipsUsing(lane, 1)).toEqual([10, 11, 13]);
    expect(clipsUsing(lane, 2)).toEqual([12]);
    expect(clipsUsing(lane, null)).toEqual([]);
  });

  it('reads a typed length as bars unless it says steps', () => {
    expect(parseLength('8')).toBe(128);
    expect(parseLength('12 bars')).toBe(192);
    expect(parseLength('4 steps')).toBe(4);
    expect(parseLength('8 steps')).toBe(8);
    expect(parseLength('900')).toBe(4096);
    expect(parseLength('6 steps')).toBeNull();
    expect(parseLength('0')).toBeNull();
    expect(parseLength('two')).toBeNull();
    expect([4, 16, 128].map(lengthLabel)).toEqual(['4 steps', '1 bar', '8 bars']);
  });
});

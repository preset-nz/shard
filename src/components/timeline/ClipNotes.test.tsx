// @vitest-environment happy-dom
import { act, type ComponentProps } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PatternNotes, Timeline, TimelineTrack } from '@/audio';
import { notesPath } from './notesPath';
import { createPlayhead } from './playhead';
import type { LaneActions } from './TimelineLane';
import { TimelineView } from './TimelineView';
import { BAR_TICKS as B } from './timelineMath';

// The notes Rust would answer, by pattern, and what was asked for.
const held = vi.hoisted(() => ({
  notes: new Map<number, PatternNotes>(),
  read: [] as number[],
}));
vi.mock('@/audio', async (original) => ({
  ...(await original<typeof import('@/audio')>()),
  patternNotes: (id: number) => {
    held.read.push(id);
    return Promise.resolve(held.notes.get(id));
  },
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const melody = (length: number, notes: PatternNotes['notes']): PatternNotes => ({
  drums: false,
  lanes: 0,
  length,
  notes,
});
const track = (preview: boolean, clips: TimelineTrack['clips'], rev = 1): TimelineTrack => ({
  preview,
  patterns: [{ id: 1, label: 'A', length: B, rev: preview ? rev : 0 }],
  clips,
});
const clip = (id: number, start: number, length: number, offset = 0) => ({
  id,
  pattern: 1,
  start,
  length,
  offset,
});
const song = (...tracks: TimelineTrack[]): Timeline => ({
  loop_start: 0,
  loop_end: B,
  selected: null,
  tracks,
});

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  held.read.length = 0;
  held.notes.set(1, melody(B, [[0, 240, 0, 0]]));
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const actions: LaneActions = {
  onSelectClip: vi.fn(),
  onSelectTrack: vi.fn(),
  onMute: vi.fn(),
  onSolo: vi.fn(),
  onPreview: vi.fn(),
};
const playhead = createPlayhead();
const draw = (timeline: Timeline, more: Partial<ComponentProps<typeof TimelineView>> = {}) =>
  act(async () =>
    root.render(
      <TimelineView
        timeline={timeline}
        names={timeline.tracks.map((_, i) => `Track ${i + 1}`)}
        bpm={120}
        selectedTrack={0}
        mix={[]}
        ruler="bars"
        repeats="blocks"
        onRuler={() => {}}
        playhead={playhead}
        actions={actions}
        initialWidth={800}
        {...more}
      />,
    ),
  );
const all = (q: string) => [...host.querySelectorAll(q)];
/** Each preview's window on the pattern's ticks, and where its passes start. */
const previews = () =>
  all('svg[data-preview]').map((svg) => ({
    box: svg.getAttribute('viewBox'),
    passes: [...svg.querySelectorAll('use')].map((u) => Number(u.getAttribute('x'))),
  }));

describe('clip contents', () => {
  it('draws none, and reads none, on a track showing its label', async () => {
    await draw(song(track(false, [clip(1, 0, 2 * B)])));
    expect(previews()).toEqual([]);
    expect(all('path[id^="clip-notes"]')).toHaveLength(0);
    expect(held.read).toEqual([]);
  });

  it('repeats the notes at each pass, in blocks or in one clip with marks', async () => {
    const t = song(track(true, [clip(1, 0, 2 * B + B / 2)]));
    await draw(t);
    expect(previews()).toEqual([
      { box: `0 0 ${B} 100`, passes: [0] },
      { box: `${B} 0 ${B} 100`, passes: [B] },
      { box: `${2 * B} 0 ${B / 2} 100`, passes: [2 * B] },
    ]);
    await draw(t, { repeats: 'marks' });
    expect(previews()).toEqual([{ box: `0 0 ${2.5 * B} 100`, passes: [0, B, 2 * B] }]);
  });

  it('honours the offset and cuts at the clip’s ends', async () => {
    await draw(song(track(true, [clip(1, B, B, B / 4)])), { repeats: 'marks' });
    // The clip starts a quarter into the pattern and ends a quarter into the next pass.
    expect(previews()).toEqual([{ box: `${B / 4} 0 ${B} 100`, passes: [0, B] }]);
  });

  it('reads a pattern when its revision changes, and every clip shows it', async () => {
    const clips = [clip(1, 0, B), clip(2, 2 * B, B)];
    await draw(song(track(true, clips)));
    await draw(song(track(true, clips)));
    expect(held.read).toEqual([1]);
    const d = () => host.querySelector('#clip-notes-1')?.getAttribute('d');
    const before = d();
    held.notes.set(1, melody(B, [[960, 240, 0, 0]]));
    await draw(song(track(true, clips, 2)));
    expect(held.read).toEqual([1, 1]);
    expect(d()).not.toBe(before);
    expect(all('use[href="#clip-notes-1"]')).toHaveLength(2);
  });

  it('draws 65,536 events as one path, and nothing for clips off screen', async () => {
    const many: PatternNotes['notes'] = Array.from({ length: 65_536 }, (_, i) => [
      i % B,
      240,
      i % 24,
      0,
    ]);
    held.notes.set(1, melody(B, many));
    // 200 bars: the view fits 252, so shrink it to see only a part.
    const far = [clip(1, 0, B), clip(2, 199 * B, B)];
    await draw(song(track(true, far)));
    expect(all('path[id^="clip-notes"]')).toHaveLength(1);
    expect(host.querySelector('#clip-notes-1')?.getAttribute('d')?.match(/M/g)).toHaveLength(
      65_536,
    );
    // The defs, then a `use` a pass: the DOM does not grow with the notes.
    expect(all('use')).toHaveLength(2);
    expect(all('svg[data-preview] *')).toHaveLength(2);
  });

  it('draws a kit’s hits by lane, and a note with no length as its step', () => {
    const hits = notesPath({
      drums: true,
      lanes: 4,
      length: B,
      notes: [
        [0, 0, 0, 0],
        [240, 0, 0, 3],
      ],
    });
    const [first, last] = [...hits.matchAll(/M(\d+) ([\d.]+)v/g)].map((m) => Number(m[2]));
    expect(last).toBeGreaterThan(first);
    expect(notesPath(melody(B, [[0, 0, 5, 0]]))).toBe(notesPath(melody(B, [[0, 240, 5, 0]])));
    // Cut at the pattern's end.
    expect(notesPath(melody(B, [[B - 240, B, 0, 0]]))).toContain(`H${B}`);
  });
});

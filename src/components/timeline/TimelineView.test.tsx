// @vitest-environment happy-dom
import { act, type ComponentProps } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Timeline, TimelineTrack } from '@/audio';
import { createPlayhead } from './playhead';
import type { LaneActions } from './TimelineLane';
import { TimelineView } from './TimelineView';
import { BAR_TICKS as B } from './timelineMath';
import { keepSame } from './useTimelineView';

// Every clip that renders is counted, so a test can say a lane did not.
const rendered = vi.hoisted(() => ({ clips: 0 }));
vi.mock('./PatternClip', async (original) => {
  const { PatternClip } = await original<typeof import('./PatternClip')>();
  const Inner = (PatternClip as unknown as { type: React.FC<object> }).type;
  return {
    PatternClip: (props: object) => {
      rendered.clips++;
      return <Inner {...props} />;
    },
  };
});

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const clipOf = (id: number, start: number, length: number, pattern = 1) => ({
  id,
  pattern,
  start,
  length,
  offset: 0,
});
const track = (...clips: TimelineTrack['clips']): TimelineTrack => ({
  preview: false,
  patterns: [{ id: 1, label: 'A', length: B, rev: 0 }],
  clips,
});
const song = (tracks: TimelineTrack[], selected: number | null = null): Timeline => ({
  loop_start: 0,
  loop_end: B,
  selected,
  tracks,
});

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  rendered.clips = 0;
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
  act(() =>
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
const all = (q: string) => [...host.querySelectorAll<HTMLElement>(q)];
const click = (el: Element) => act(() => (el as HTMLElement).click());

describe('the timeline, drawn', () => {
  it('says what to do in an empty lane', () => {
    draw(song([track()]));
    expect(host.textContent).toContain('Drag to draw a clip');
    expect(all('[data-clip]')).toHaveLength(0);
  });

  it('draws a clip going round as linked blocks, or as one clip with marks', () => {
    const t = song([track(clipOf(7, 0, 4 * B))], 7);
    draw(t);
    expect(all('[data-clip="7"]')).toHaveLength(4);
    expect(all('[data-clip="7"][data-mark="selected"]')).toHaveLength(4);
    expect(all('[data-repeat]')).toHaveLength(0);
    expect(all('[data-song-end]')).toHaveLength(1);
    draw(t, { repeats: 'marks' });
    expect(all('[data-clip="7"]')).toHaveLength(1);
    expect(all('[data-repeat]')).toHaveLength(3);
  });

  it('marks the other clips of the selected pattern, on its own track only', () => {
    draw(song([track(clipOf(1, 0, B), clipOf(2, 2 * B, B)), track(clipOf(3, 0, B))], 1));
    const mark = (id: number) =>
      host.querySelector(`[data-clip="${id}"]`)?.getAttribute('data-mark');
    expect([mark(1), mark(2), mark(3)]).toEqual(['selected', 'linked', null]);
  });

  it('draws twelve tracks, each in its lane', () => {
    draw(song(Array.from({ length: 12 }, (_, i) => track(clipOf(i + 1, 0, B)))));
    expect(all('[data-lane]')).toHaveLength(12);
    expect(all('[data-clip]')).toHaveLength(12);
  });

  it('fits 200 bars with room after, and a label every few bars', () => {
    draw(song([track(clipOf(1, 0, 200 * B))]));
    expect(all('[data-clip]')).toHaveLength(200);
    const labels = all('[data-mark]:not([data-clip])').map((e) => e.textContent);
    expect(labels.slice(0, 3)).toEqual(['1', '33', '65']);
  });

  it('turns the ruler to seconds', () => {
    draw(song([track()]), { ruler: 'seconds' });
    expect(host.textContent).toContain('Seconds');
    expect(host.textContent).toContain('0:00');
  });

  it('selects the clip or the track clicked', () => {
    draw(song([track(clipOf(5, 0, B))]));
    click(all('[data-clip="5"]')[0]);
    expect(actions.onSelectClip).toHaveBeenLastCalledWith(5);
    click(all('button[title="Track 1"]')[0]);
    expect(actions.onSelectTrack).toHaveBeenLastCalledWith(0);
  });

  it('moves the playhead without rendering a lane', () => {
    draw(song([track(clipOf(1, 0, B)), track(clipOf(2, 0, 2 * B))]));
    const before = rendered.clips;
    const at = () => host.querySelector<HTMLElement>('[data-playhead]')?.style.left;
    const left = at();
    act(() => playhead.set(B));
    expect(at()).not.toBe(left);
    expect(rendered.clips).toBe(before);
  });
});

describe('a timeline read again', () => {
  it('keeps what did not change, so only a changed lane renders', () => {
    const a = song([track(clipOf(1, 0, B)), track(clipOf(2, 0, B))]);
    expect(keepSame(a, structuredClone(a))).toBe(a);
    const b = structuredClone(a);
    b.tracks[1].clips[0].length = 2 * B;
    const kept = keepSame(a, b);
    expect(kept.tracks[0]).toBe(a.tracks[0]);
    expect(kept.tracks[1]).not.toBe(a.tracks[1]);
  });
});

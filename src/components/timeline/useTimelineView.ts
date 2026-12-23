import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { getTimeline, type Timeline, type Tracker } from '@/audio';
import { usePersistedState } from '@/lib/persisted';
import { createPlayhead } from './playhead';
import type { TimelineHandle } from './TimelineView';
import type { RepeatStyle, Ruler } from './timelineMath';

/**
 * `next`, keeping the objects of `prev` for whatever did not change, so only
 * the lanes of a changed track render again.
 */
export function keepSame(prev: Timeline | null, next: Timeline): Timeline {
  if (!prev) return next;
  const tracks = next.tracks.map((t, i) =>
    JSON.stringify(t) === JSON.stringify(prev.tracks[i]) ? prev.tracks[i] : t,
  );
  const same =
    tracks.length === prev.tracks.length &&
    tracks.every((t, i) => t === prev.tracks[i]) &&
    prev.loop_start === next.loop_start &&
    prev.loop_end === next.loop_end &&
    prev.selected === next.selected;
  return same ? prev : { ...next, tracks };
}

/**
 * The timeline as Rust has it, and how it is drawn. It is read again whenever
 * the tracker is (every edit, undo, open and agent reply hands the window a
 * new one), so it holds no id across a reload. The ruler and the repeats are
 * View choices, remembered across launches and no part of the document.
 */
export function useTimelineView(tracker: Tracker | null) {
  const [timeline, setTimeline] = useState<Timeline | null>(null);
  const [ruler, setRuler] = usePersistedState<Ruler>('shard.timeline.ruler', 'bars');
  const [repeats, setRepeats] = usePersistedState<RepeatStyle>('shard.timeline.repeats', 'blocks');
  const handle = useRef<TimelineHandle>(null);
  const playhead = useMemo(() => createPlayhead(), []);
  const seq = useRef(0);

  /** Takes a timeline Rust answered with; an earlier read still on its way is dropped. */
  const show = useCallback((next: Timeline) => {
    seq.current++;
    setTimeline((prev) => keepSame(prev, next));
  }, []);

  useEffect(() => {
    if (!tracker) return;
    const mine = ++seq.current;
    getTimeline().then(
      (next) => {
        if (mine === seq.current) setTimeline((prev) => keepSame(prev, next));
      },
      () => {},
    );
  }, [tracker]);

  return { timeline, show, ruler, setRuler, repeats, setRepeats, handle, playhead };
}

import { useCallback } from 'react';
import type { PlayMode } from '@/audio';
import { usePersistedState } from '@/lib/persisted';

/** The window's two views: a track's steps, or a patch's lanes. */
export type View = 'tracker' | 'soundscape';

/** What a mode button says. */
export type PlayChoice = 'song' | 'loop' | 'once';

/**
 * What a view's choice plays. In the Track view all three are the timeline's.
 * In the Patch view Loop and Once play the patch alone, and Song plays the
 * timeline as the Track view would.
 */
export function playModeOf(view: View, patch: PlayChoice, timeline: PlayChoice): PlayMode {
  if (view === 'tracker') return { timeline };
  return patch === 'song' ? { timeline } : { patch };
}

/**
 * Each view's own choice of what Play plays, remembered across launches.
 * `choose` sets the view's and sends it; switching view sends nothing.
 */
export function usePlayChoice(view: View, send: (mode: PlayMode) => void) {
  const [patch, setPatch] = usePersistedState<PlayChoice>('shard.playMode', 'song');
  const [timeline, setTimeline] = usePersistedState<PlayChoice>('shard.timelineMode', 'loop');
  const choose = useCallback(
    (next: PlayChoice) => {
      if (view === 'tracker') setTimeline(next);
      else setPatch(next);
      send(view === 'tracker' ? playModeOf(view, patch, next) : playModeOf(view, next, timeline));
    },
    [view, patch, timeline, setPatch, setTimeline, send],
  );
  return {
    shown: view === 'tracker' ? timeline : patch,
    mode: playModeOf(view, patch, timeline),
    choose,
  };
}

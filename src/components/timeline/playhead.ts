import { useSyncExternalStore } from 'react';

/**
 * Where the playhead is, in ticks, outside React's render tree. The meters set
 * it 30 times a second, and only what reads it renders: the ruler's mark and
 * the line over the lanes, never a lane.
 */
export interface PlayheadStore {
  get: () => number;
  set: (tick: number) => void;
  subscribe: (listener: () => void) => () => void;
}

export function createPlayhead(initial = 0): PlayheadStore {
  let value = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set: (tick) => {
      if (tick === value) return;
      value = tick;
      for (const l of listeners) l();
    },
    subscribe: (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
  };
}

export const usePlayhead = (store: PlayheadStore): number =>
  useSyncExternalStore(store.subscribe, store.get, store.get);

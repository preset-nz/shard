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

/** A value outside React's render tree: only what subscribes renders when it changes. */
export function createStore<T>(initial: T) {
  let value = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set: (next: T) => {
      if (next === value) return;
      value = next;
      for (const l of listeners) l();
    },
    subscribe: (l: () => void) => {
      listeners.add(l);
      return () => {
        listeners.delete(l);
      };
    },
  };
}

export const createPlayhead = (initial = 0): PlayheadStore => createStore(initial);

export const usePlayhead = (store: PlayheadStore): number =>
  useSyncExternalStore(store.subscribe, store.get, store.get);

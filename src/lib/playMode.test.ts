import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PlayMode } from '@/audio';
import { playModeOf, usePlayChoice, type View } from './playMode';

// The hooks without a renderer: a call is a fresh mount reading what was
// stored, which is what a relaunch is.
vi.mock('react', () => ({
  useCallback: <T>(f: T) => f,
  useState: <T>(init: () => T) => [
    init(),
    (next: T | ((prev: T) => T)) => {
      if (typeof next === 'function') (next as (prev: T) => T)(init());
    },
  ],
}));

const stored = new Map<string, string>();
beforeEach(() => {
  stored.clear();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => stored.get(k) ?? null,
    setItem: (k: string, v: string) => stored.set(k, v),
  });
});
afterEach(() => vi.unstubAllGlobals());

const sent: PlayMode[] = [];
const send = (mode: PlayMode) => sent.push(mode);
const mount = (view: View) => usePlayChoice(view, send);
beforeEach(() => {
  sent.length = 0;
});

describe('what Play plays', () => {
  it('starts the Track view on Loop and the Patch view on Song', () => {
    expect(mount('tracker').shown).toBe('loop');
    expect(mount('soundscape').shown).toBe('song');
    // Song in the Patch view is the timeline, as the Track view has it.
    expect(mount('soundscape').mode).toEqual({ timeline: 'loop' });
  });

  it('remembers each view its own choice', () => {
    mount('tracker').choose('once');
    mount('soundscape').choose('loop');
    expect(stored.get('shard.timelineMode')).toBe('"once"');
    expect(stored.get('shard.playMode')).toBe('"loop"');
    expect(mount('tracker').shown).toBe('once');
    expect(mount('soundscape').shown).toBe('loop');
    expect(sent).toEqual([{ timeline: 'once' }, { patch: 'loop' }]);
  });

  it('keeps a choice stored before the Track view had its own', () => {
    stored.set('shard.playMode', '"once"');
    expect(mount('soundscape').mode).toEqual({ patch: 'once' });
    expect(mount('tracker').mode).toEqual({ timeline: 'loop' });
  });

  it('sends nothing on a switch of view', () => {
    mount('tracker');
    mount('soundscape');
    mount('tracker');
    expect(sent).toEqual([]);
  });

  it('plays the patch alone only from the Patch view', () => {
    expect(playModeOf('tracker', 'once', 'song')).toEqual({ timeline: 'song' });
    expect(playModeOf('soundscape', 'once', 'song')).toEqual({ patch: 'once' });
    expect(playModeOf('soundscape', 'song', 'once')).toEqual({ timeline: 'once' });
  });
});

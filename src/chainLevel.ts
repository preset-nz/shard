/**
 * Which chain the Effect menu and Backspace act on, and what keeps an open
 * effect of a track's (epic 65). An effect's own level says where a move or a
 * removal goes; these answer the rest.
 */

import { useEffect, useRef } from 'react';
import type { ChainLevel } from '@/audio';
import { type Layer, type NodeInfo, nodeById } from '@/scope';
import { type Selection, useSelection } from '@/stores/selection';

/** The level of the selected effect, or null when none is selected. */
export function selectedFxLayer(selection: Selection): Layer | null {
  const node = selection?.kind === 'node' ? nodeById(selection.id) : null;
  return node?.fx ? node.layer : null;
}

export interface Showing {
  /** Whether the Track view is up, rather than the Patch view. */
  trackView: boolean;
  /** Whether a clip is open on the selected track, its editor folded or not. */
  clipOpen: boolean;
  /** The selected effect's level. */
  fx: Layer | null;
}

/** Where Effect › Add Effect adds. */
export function chainLevel({ trackView, clipOpen, fx }: Showing): ChainLevel {
  if (!trackView) return 'patch';
  return clipOpen || fx === 'track' ? 'track' : 'arrangement';
}

/** Whether a selection may stay when the view changes: each edits its own levels. */
export function belongsTo(selection: Selection, trackView: boolean): boolean {
  if (!selection) return true;
  const layer = selection.kind === 'node' ? nodeById(selection.id)?.layer : 'patch';
  return trackView ? layer === 'arrangement' || layer === 'track' : layer === 'patch';
}

/**
 * Whether Backspace and Edit › Delete take the selected effect. Not a track's
 * while a clip is open: they belong to the clip then, and Remove Effect has a
 * key of its own.
 */
export function deleteTakesFx({ clipOpen, fx }: Showing): boolean {
  return fx !== null && !(fx === 'track' && clipOpen);
}

/** What the Effect menu can do with the selected effect, by its place in its chain. */
export function fxMoves(chain: NodeInfo[], selection: Selection) {
  const at = selection?.kind === 'node' ? chain.findIndex((n) => n.id === selection.id) : -1;
  return { remove: at >= 0, earlier: at > 0, later: at >= 0 && at < chain.length - 1 };
}

/**
 * Closes the open effect of a track's when another track is selected, or when
 * it leaves the chain (undone, say). Its id names the selected track, so left
 * open it would turn into the other track's.
 */
export function useTrackFxSelection(track: number, chain: NodeInfo[]) {
  const was = useRef({ track, ids: [] as string[] });
  const key = chain.map((n) => n.id).join(' ');
  useEffect(() => {
    const before = was.current;
    const ids = key === '' ? [] : key.split(' ');
    was.current = { track, ids };
    const { selection, clear } = useSelection.getState();
    if (selection?.kind !== 'node' || selectedFxLayer(selection) !== 'track') return;
    // One just added is selected before the chain has it.
    const left = before.ids.includes(selection.id) && !ids.includes(selection.id);
    if (before.track !== track || left) clear();
  }, [track, key]);
}

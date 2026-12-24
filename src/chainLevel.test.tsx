// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import type { ParamInfo } from '@/audio';
import {
  belongsTo,
  chainLevel,
  deleteTakesFx,
  fxMoves,
  selectedFxLayer,
  useTrackFxSelection,
} from '@/chainLevel';
import { fxChain, type NodeInfo, nodeById, registerParamScope, valuesById } from '@/scope';
import { type Selection, useSelection } from '@/stores/selection';

const row = (id: string): ParamInfo => ({
  id,
  name: id,
  description: '',
  min: 0,
  max: 1,
  default: 0,
  taper: 'linear',
  unit: '',
  steps: null,
  step_names: [],
  smooth_ms: 0,
});
/** One level's effect rows: three effects and four places. */
const table = (prefix: string) =>
  [
    'fx.0.reverb.on',
    'fx.0.reverb.mix',
    'fx.1.delay.on',
    'fx.1.delay.mix',
    'fx.2.reverb.on',
    'fx.2.reverb.mix',
    'fx.order.0',
    'fx.order.1',
    'fx.order.2',
    'fx.order.3',
  ].map((id) => row(`${prefix}${id}`));
const tables = ['', 'track.', 'arrangement.'].map(table);
const order = (...places: number[]) => [0, 0, 0, 0, 0, 0, ...places];

const node = (id: string): Selection => ({ kind: 'node', id });
const REVERB = 'track.fx.0.reverb';
const DELAY = 'track.fx.1.delay';

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  registerParamScope(tables.flat());
});

describe('a track’s chain', () => {
  it('is read from its own rows, in chain order, beside the other levels', () => {
    const values = valuesById(tables, [order(1, 0, 0, 0), order(2, 0, 1, 0), order(3, 2, 1, 0)]);
    const ids = (layer: 'patch' | 'track' | 'arrangement') =>
      fxChain(values, layer).map((n) => n.id);
    expect(ids('patch')).toEqual(['fx.0.reverb']);
    expect(ids('track')).toEqual([DELAY, REVERB]);
    expect(ids('arrangement')).toEqual([
      'arrangement.fx.2.reverb',
      'arrangement.fx.1.delay',
      'arrangement.fx.0.reverb',
    ]);
    expect(nodeById(DELAY)?.layer).toBe('track');
  });
});

describe('the level the Effect menu adds to', () => {
  const at = (trackView: boolean, clipOpen: boolean, sel: Selection) =>
    chainLevel({ trackView, clipOpen, fx: selectedFxLayer(sel) });

  it('is the patch in the Patch view', () => {
    expect(at(false, false, null)).toBe('patch');
    expect(at(false, true, null)).toBe('patch');
  });
  it('is the arrangement while its lanes show', () => {
    expect(at(true, false, null)).toBe('arrangement');
    expect(at(true, false, node('arrangement.fx.0.reverb'))).toBe('arrangement');
    expect(at(true, false, node('arrangement.amp'))).toBe('arrangement');
  });
  it('is the track with a clip open, or with one of its effects open', () => {
    expect(at(true, true, null)).toBe('track');
    expect(at(true, true, node('arrangement.fx.0.reverb'))).toBe('track');
    expect(at(true, false, node(REVERB))).toBe('track');
  });
});

describe('the selected effect', () => {
  it('stays in the view that edits it', () => {
    expect(belongsTo(node(REVERB), true)).toBe(true);
    expect(belongsTo(node(REVERB), false)).toBe(false);
    expect(belongsTo(node('arrangement.amp'), true)).toBe(true);
    expect(belongsTo(node('fx.0.reverb'), true)).toBe(false);
    expect(belongsTo(node('fx.0.reverb'), false)).toBe(true);
    expect(belongsTo({ kind: 'lfo', id: 1 }, true)).toBe(false);
  });

  it('gives Backspace up to an open clip only when it is a track’s', () => {
    const takes = (clipOpen: boolean, sel: Selection) =>
      deleteTakesFx({ trackView: true, clipOpen, fx: selectedFxLayer(sel) });
    expect(takes(false, node(REVERB))).toBe(true);
    expect(takes(true, node(REVERB))).toBe(false);
    expect(takes(true, node('arrangement.fx.0.reverb'))).toBe(true);
    expect(takes(false, node('arrangement.amp'))).toBe(false);
    expect(takes(false, null)).toBe(false);
  });

  it('moves where its chain has room', () => {
    const chain = [REVERB, DELAY].map((id) => nodeById(id) as NodeInfo);
    expect(fxMoves(chain, node(REVERB))).toEqual({ remove: true, earlier: false, later: true });
    expect(fxMoves(chain, node(DELAY))).toEqual({ remove: true, earlier: true, later: false });
    const none = { remove: false, earlier: false, later: false };
    expect(fxMoves(chain, node('track.fx.2.reverb'))).toEqual(none);
    expect(fxMoves(chain, null)).toEqual(none);
  });
});

function Probe({ track, ids }: { track: number; ids: string[] }) {
  useTrackFxSelection(
    track,
    ids.map((id) => nodeById(id) as NodeInfo),
  );
  return null;
}

describe('an open effect of a track’s', () => {
  let root: Root;
  const show = (track: number, ids: string[]) =>
    act(() => root.render(<Probe track={track} ids={ids} />));
  const open = () => useSelection.getState().selection;

  beforeEach(() => {
    root = createRoot(document.createElement('div'));
    show(0, [REVERB, DELAY]);
    useSelection.getState().select(node(REVERB));
  });
  afterEach(() => act(() => root.unmount()));

  it('closes when another track is selected, one with the same effect too', () => {
    show(1, [REVERB, DELAY]);
    expect(open()).toBeNull();
  });
  it('stays through a move, and closes when it leaves the chain', () => {
    show(0, [DELAY, REVERB]);
    expect(open()).toEqual(node(REVERB));
    show(0, [DELAY]);
    expect(open()).toBeNull();
  });
  it('stays while one just added is not in the chain yet', () => {
    useSelection.getState().select(node('track.fx.2.reverb'));
    show(0, [DELAY]);
    expect(open()).toEqual(node('track.fx.2.reverb'));
  });
  it('leaves an arrangement effect open', () => {
    useSelection.getState().select(node('arrangement.fx.0.reverb'));
    show(1, []);
    expect(open()).toEqual(node('arrangement.fx.0.reverb'));
  });
});

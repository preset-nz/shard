// @vitest-environment happy-dom
import type { FieldRendererProps } from '@preset.nz/facets';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { LfoRecord, ParamInfo } from '@/audio';
import { ParamRow, type ParamRowContext } from '@/components/ParamRow';

const lfo = (id: number, name: string): LfoRecord => ({
  id,
  name,
  rate: 1,
  shape: 'sine',
  phase: 0,
});
const def = (id: string): ParamInfo => ({
  id,
  name: 'Mix',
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

/** The link menu of a parameter's row: whose modulators it offers. */
describe('a row’s link menu', () => {
  let root: Root;
  let host: HTMLElement;
  const onLink = vi.fn();
  const onLinkNew = vi.fn();

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    onLink.mockClear();
    onLinkNew.mockClear();
    host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  const items = () => [...document.querySelectorAll('[role="menuitem"]')] as HTMLElement[];
  const item = (text: string) => items().find((i) => i.textContent?.trim().startsWith(text));
  /** Draws the row, opens its menu and then *Link to*. Answers the choices. */
  const open = async (id: string, globals = [lfo(7, 'Slow')]) => {
    const ctx = {
      defs: [],
      heard: {},
      mod: { lfos: [lfo(1, 'LFO 1')], envelopes: [], globals, links: {}, refused: [] },
      midi: { mappings: {}, knobs: [], learning: null },
      onLink,
      onLinkNew,
    } as unknown as ParamRowContext;
    const field = { id, def: def(id) };
    await act(async () =>
      root.render(
        <ParamRow
          {...({ field, value: 0.5, ctx, onChange() {} } as unknown as FieldRendererProps)}
        />,
      ),
    );
    const row = host.querySelector('[title=""]') ?? host.firstElementChild;
    await act(async () => {
      row?.dispatchEvent(
        new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }),
      );
    });
    const before = new Set(items());
    await act(async () => item('Link to')?.click());
    return items()
      .filter((i) => !before.has(i))
      .map((i) => i.textContent?.trim());
  };

  it('offers a patch’s row its own modulators, the globals and three new ones', async () => {
    expect(await open('grain.size')).toEqual([
      '∿ LFO 1',
      '∿ Slow',
      'New LFO',
      'New envelope',
      'New global LFO',
    ]);
  });

  it('offers a track’s effect only the global LFOs and a new one', async () => {
    const id = 'track.fx.0.reverb.mix';
    expect(await open(id)).toEqual(['∿ Slow', 'New global LFO']);
    await act(async () => item('∿ Slow')?.click());
    expect(onLink).toHaveBeenCalledWith(id, 7, 0.375, 0.625);
  });

  it('offers a new global LFO when there is none', async () => {
    const id = 'track.fx.0.reverb.mix';
    expect(await open(id, [])).toEqual(['New global LFO']);
    await act(async () => item('New global LFO')?.click());
    expect(onLinkNew).toHaveBeenCalledWith(id, 'global-lfo', 0.375, 0.625);
  });
});

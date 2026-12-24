// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AddMenu } from '@/components/AddMenu';
import { TrackFader } from '@/components/TrackFader';

/** The track's card with its Effects section: whose clicks are whose. */
describe('the card with effects', () => {
  let root: Root;
  let host: HTMLElement;
  const onSelect = vi.fn();
  const onAdd = vi.fn();

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    onSelect.mockClear();
    onAdd.mockClear();
    host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root.render(
        <TrackFader
          name="Track 1"
          gain={1}
          selected={false}
          mix={undefined}
          duck={{ by: null, depth: 0.5, release: 100, key_only: false }}
          keys={[]}
          onSelect={onSelect}
          onGain={() => {}}
          onDuckedBy={() => {}}
          onDuck={() => {}}
          onMute={() => {}}
          onSolo={() => {}}
          preview={false}
          onPreview={() => {}}
          effects={
            <>
              <p>a row</p>
              <AddMenu
                title="Add an effect"
                choices={[{ kind: 'reverb', label: 'Reverb' }]}
                onAdd={onAdd}
              />
            </>
          }
        />,
      ),
    );
  });
  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  const click = (el: Element | null | undefined) =>
    act(async () => {
      (el as HTMLElement).click();
    });

  it('answers a click on its name once', async () => {
    await click([...host.querySelectorAll('button')].find((b) => b.textContent === 'Track 1'));
    expect(onSelect).toHaveBeenCalledTimes(1);
  });

  it('leaves a click among its effects, and in their + menu, to them', async () => {
    await click(host.querySelector('p'));
    await click(host.querySelector('[title="Add an effect"]'));
    const item = document.querySelector('[role="menuitem"]');
    expect(item && !host.contains(item)).toBe(true);
    await click(item);
    expect(onAdd).toHaveBeenCalledWith('reverb');
    expect(onSelect).not.toHaveBeenCalled();
  });
});

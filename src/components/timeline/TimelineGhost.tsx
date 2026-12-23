import { useSyncExternalStore } from 'react';
import { LANE_H, LANE_TOP, type Preview, type Span } from './gestures';
import { HEADER_W } from './TimelineLane';
import { blocks, type Viewport, xOf } from './timelineMath';

export interface PreviewStore {
  get: () => Preview | null;
  subscribe: (listener: () => void) => () => void;
}

export const usePreview = (store: PreviewStore) =>
  useSyncExternalStore(store.subscribe, store.get, store.get);

/**
 * What a drag over the lanes would do: the clip as it would be, and a veil over
 * what would no longer be there. It reads the store itself, so no lane renders
 * while something is dragged.
 */
export function TimelineGhost({
  store,
  view,
  width,
}: {
  store: PreviewStore;
  view: Viewport;
  width: number;
}) {
  const preview = usePreview(store);
  if (!preview) return null;
  const box = (s: Span) => ({
    left: xOf(s.start, view),
    width: Math.max(1, xOf(s.end, view) - xOf(s.start, view)),
    top: LANE_TOP + s.track * LANE_H,
    height: LANE_H - 1,
  });
  const g = preview.ghost;
  return (
    <div
      aria-hidden
      className="pointer-events-none absolute top-0 bottom-0 overflow-hidden"
      style={{ left: HEADER_W, width }}
    >
      {preview.gone.map((s) => (
        <div
          key={`${s.track}:${s.start}`}
          data-gone
          className="absolute bg-background/75"
          style={box(s)}
        />
      ))}
      {g && (
        <div
          data-ghost={g.refused ? 'refused' : g.copy ? 'copy' : 'clip'}
          className={`absolute overflow-hidden border text-[9.5px] leading-[11px] ${
            g.refused
              ? 'border-dashed border-muted-foreground/60 bg-background/60'
              : 'border-primary bg-primary/10 text-foreground'
          }`}
          style={box(g)}
        >
          {/* Refused, the outline and the cursor say so: a bar is too narrow for words. */}
          {!g.refused && (
            <span className="absolute top-0 left-[3px] whitespace-nowrap">
              {`${g.copy ? '+ ' : ''}${g.label}`}
            </span>
          )}
          {!g.refused &&
            blocks(g.start, g.end - g.start, g.offset, g.patternLength)
              .slice(1)
              .map((b) => (
                <span
                  key={b.start}
                  className="absolute bottom-0 h-2 w-px bg-primary/70"
                  style={{ left: xOf(b.start, view) - xOf(g.start, view) - 1 }}
                />
              ))}
        </div>
      )}
    </div>
  );
}

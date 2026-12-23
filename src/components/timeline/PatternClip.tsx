import { memo } from 'react';
import type { TimelineClip } from '@/audio';
import { blocks, type RepeatStyle, type Viewport, xOf } from './timelineMath';

/** The narrowest block that holds its name. */
const NAMED_PX = 14;

/** How a clip is drawn against the selection: itself, or another clip of the same pattern. */
export type ClipMark = 'selected' | 'linked' | null;

/**
 * One clip on its lane, in the Quiet look: a top and a left edge, no fill, the
 * pattern's name. A clip longer than its pattern is drawn as a block a pass,
 * or as one block with a mark at each.
 */
export const PatternClip = memo(function PatternClip({
  clip,
  label,
  patternLength,
  view,
  width,
  repeats,
  mark,
  onSelect,
}: {
  clip: TimelineClip;
  label: string;
  patternLength: number;
  view: Viewport;
  /** The lane's width: what is off screen is not drawn. */
  width: number;
  repeats: RepeatStyle;
  mark: ClipMark;
  onSelect: (id: number) => void;
}) {
  const passes = blocks(clip.start, clip.length, clip.offset, patternLength);
  const drawn =
    repeats === 'blocks' ? passes : [{ start: clip.start, end: clip.start + clip.length }];
  const look =
    mark === 'selected'
      ? 'border-primary bg-primary/7 text-foreground'
      : mark === 'linked'
        ? 'border-primary/45 text-muted-foreground'
        : 'border-foreground/15 text-muted-foreground hover:text-foreground';
  return (
    <>
      {drawn.map((b) => {
        const left = xOf(b.start, view);
        const w = xOf(b.end, view) - left;
        if (left + w < 0 || left > width) return null;
        // The name stays in view while the block's start is scrolled off.
        const pad = Math.max(0, -left - 1);
        return (
          <button
            key={b.start}
            type="button"
            tabIndex={-1}
            data-clip={clip.id}
            data-mark={mark ?? undefined}
            aria-label={`Clip ${label}`}
            aria-pressed={mark === 'selected'}
            // Keep focus off it, so Space still starts playback.
            onMouseDown={(e) => e.preventDefault()}
            onClick={(e) => {
              e.stopPropagation();
              onSelect(clip.id);
            }}
            className={`absolute top-px bottom-px overflow-hidden border-t border-l p-0 ${look}`}
            style={{ left: left + 1, width: Math.max(1, w - 2) }}
          >
            {w >= NAMED_PX && (
              <span
                className="absolute top-0 whitespace-nowrap text-[9.5px] leading-[11px] font-[450]"
                style={{ left: 3 + pad }}
              >
                {label}
              </span>
            )}
          </button>
        );
      })}
      {repeats === 'marks' &&
        passes.slice(1).map((b) => {
          const x = xOf(b.start, view);
          if (x < 0 || x > width) return null;
          return (
            <span
              key={b.start}
              data-repeat
              aria-hidden
              className={`pointer-events-none absolute bottom-px h-2 w-px ${
                mark ? 'bg-primary/70' : 'bg-foreground/30'
              }`}
              style={{ left: x }}
            />
          );
        })}
    </>
  );
});

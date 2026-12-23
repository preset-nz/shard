import { type HTMLAttributes, memo } from 'react';
import { type PlayheadStore, usePlayhead } from './playhead';
import { type PreviewStore, usePreview } from './TimelineGhost';
import { HEADER_W } from './TimelineLane';
import { type Mark, type Ruler, type Viewport, xOf } from './timelineMath';

/** Room a label needs to the right of its line. */
const LABEL_PX = 30;

/** The ruler: bar numbers or times, the loop region over them, and the playhead's mark. */
export const TimelineRuler = memo(function TimelineRuler({
  ruler,
  marks,
  view,
  width,
  loopStart,
  loopEnd,
  playhead,
  areaRef,
  preview,
  gestures,
}: {
  ruler: Ruler;
  marks: Mark[];
  view: Viewport;
  width: number;
  loopStart: number;
  loopEnd: number;
  playhead: PlayheadStore;
  /** The scale's box, which the view measures: the lanes are as wide. */
  areaRef: React.Ref<HTMLDivElement>;
  /** The loop region while it is being dragged. */
  preview: PreviewStore;
  /** The pointer's handlers, for a click to seek and a drag to set the loop. */
  gestures: HTMLAttributes<HTMLDivElement>;
}) {
  return (
    <div className="flex h-[18px] shrink-0">
      <div
        className="shrink-0 pl-0 text-[11px] leading-[18px] text-muted-foreground"
        style={{ width: HEADER_W }}
      >
        {ruler === 'bars' ? 'Bars' : 'Seconds'}
      </div>
      <div
        ref={areaRef}
        data-ruler
        className="relative min-w-0 flex-1 data-[cursor=resize]:cursor-ew-resize"
        {...gestures}
      >
        {/* Room above, so the thin loop bar can be taken hold of. */}
        <div className="absolute inset-x-0 -top-2 bottom-0" />
        {marks.map((m) => {
          const x = xOf(m.tick, view);
          if (x < -0.5 || x > width) return null;
          // The last label turns to its line's left rather than be cut off.
          const last = x + LABEL_PX > width;
          return (
            <span
              key={m.tick}
              data-mark
              className={`absolute top-0 h-full border-border font-mono text-[10px] leading-[14px] whitespace-nowrap text-muted-foreground ${
                last ? '-translate-x-full border-r pr-[3px]' : 'border-l pl-[3px]'
              }`}
              style={{ left: last ? Math.min(width, x + 1) : x }}
            >
              {m.label}
            </span>
          );
        })}
        <RulerLoop preview={preview} start={loopStart} end={loopEnd} view={view} width={width} />
        <RulerPlayhead store={playhead} view={view} width={width} />
      </div>
    </div>
  );
});

/** Reads the store itself, so a moving playhead redraws this and nothing else. */
function RulerPlayhead({
  store,
  view,
  width,
}: {
  store: PlayheadStore;
  view: Viewport;
  width: number;
}) {
  const x = xOf(usePlayhead(store), view);
  if (x < 0 || x > width) return null;
  return (
    <svg
      width="9"
      height="6"
      className="pointer-events-none absolute bottom-0 fill-primary"
      style={{ left: x - 4 }}
      aria-hidden="true"
    >
      <path d="M0 0H9L4.5 6Z" />
    </svg>
  );
}

/** The loop region's bar, where it is or where a drag would put it. */
function RulerLoop({
  preview,
  start,
  end,
  view,
  width,
}: {
  preview: PreviewStore;
  start: number;
  end: number;
  view: Viewport;
  width: number;
}) {
  const dragged = usePreview(preview)?.loop;
  const x = Math.max(0, xOf(dragged?.start ?? start, view));
  const w = Math.min(width, xOf(dragged?.end ?? end, view)) - x;
  if (w <= 0) return null;
  return (
    <div
      data-loop
      aria-hidden
      className="pointer-events-none absolute -top-[3px] h-0.5 bg-primary"
      style={{ left: x, width: w }}
    />
  );
}

import { memo } from 'react';
import { type PlayheadStore, usePlayhead } from './playhead';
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
}) {
  const loopX = Math.max(0, xOf(loopStart, view));
  const loopW = Math.min(width, xOf(loopEnd, view)) - loopX;
  return (
    <div className="flex h-[18px] shrink-0">
      <div
        className="shrink-0 pl-0 text-[11px] leading-[18px] text-muted-foreground"
        style={{ width: HEADER_W }}
      >
        {ruler === 'bars' ? 'Bars' : 'Seconds'}
      </div>
      <div ref={areaRef} className="relative min-w-0 flex-1">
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
        {loopW > 0 && (
          <div
            data-loop
            aria-hidden
            className="absolute -top-[3px] h-0.5 bg-primary"
            style={{ left: loopX, width: loopW }}
          />
        )}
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

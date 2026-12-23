import { Icons, ToggleGroup, ToggleGroupItem } from '@preset.nz/ux-kit';
import {
  memo,
  type Ref,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { audible, type ClipEdit, type MixState, type Timeline } from '@/audio';
import { PaneHeader } from '@/components/PaneHeader';
import { ClipNotes } from './ClipNotes';
import { type PlayheadStore, usePlayhead } from './playhead';
import { TempoSwing } from './TempoSwing';
import { TimelineGhost } from './TimelineGhost';
import { HEADER_W, type LaneActions, TimelineLane } from './TimelineLane';
import { TimelineRuler } from './TimelineRuler';
import {
  barMarks,
  clampViewport,
  fitViewport,
  pageView,
  panBy,
  type RepeatStyle,
  type Ruler,
  secondMarks,
  songEnd,
  type Viewport,
  viewLength,
  xOf,
  zoomAround,
} from './timelineMath';
import { useTimelineGestures } from './useTimelineGestures';

export interface TimelineHandle {
  zoomIn: () => void;
  zoomOut: () => void;
  fit: () => void;
}

const ZOOM_STEP = 1.6;

/** What a drag from where the pointer is would do, as the gestures mark it. */
const CURSORS = [
  'data-[cursor=resize]:cursor-ew-resize data-[cursor=resize]:[&_*]:cursor-ew-resize',
  'data-[cursor=move]:cursor-grab data-[cursor=move]:[&_*]:cursor-grab',
  'data-[cursor=moving]:cursor-grabbing data-[cursor=moving]:[&_*]:cursor-grabbing',
  'data-[cursor=copy]:cursor-copy data-[cursor=copy]:[&_*]:cursor-copy',
  'data-[cursor=draw]:cursor-crosshair data-[cursor=draw]:[&_[data-lane]>div+div]:cursor-crosshair',
  'data-[cursor=refused]:cursor-not-allowed data-[cursor=refused]:[&_*]:cursor-not-allowed',
].join(' ');

/**
 * The song across the top of the Track view (epic 64): a lane a track, its
 * clips in time, the ruler, the loop region and the playhead. Scroll, pinch
 * and Cmd+scroll move the view; a click selects. It is memoised and fed the
 * playhead through a store, so the meters' polling renders nothing here.
 */
export const TimelineView = memo(function TimelineView({
  timeline,
  names,
  bpm,
  selectedTrack,
  mix,
  ruler,
  repeats,
  onRuler,
  playhead,
  actions,
  handle,
  drums = [],
  onEdit,
  onSeek,
  onFocus,
  swing = 0,
  onTempoSwing,
  collapsed = false,
  onCollapsed,
  below = false,
  onSwap,
  initialWidth = 0,
}: {
  timeline: Timeline;
  /** The tracks' names, in order. */
  names: string[];
  bpm: number;
  selectedTrack: number;
  mix: MixState[];
  ruler: Ruler;
  repeats: RepeatStyle;
  onRuler: (ruler: Ruler) => void;
  playhead: PlayheadStore;
  actions: LaneActions;
  handle?: Ref<TimelineHandle>;
  /** Which tracks are drums: a clip can't move to or from one. */
  drums?: boolean[];
  /** One edit to the clips or the loop, from a gesture. */
  onEdit?: (edit: ClipEdit) => void;
  onSeek?: (tick: number) => void;
  /** Whether the timeline has the focus, which gives it Delete and Duplicate. */
  onFocus?: (focused: boolean) => void;
  swing?: number;
  onTempoSwing?: (change: { tempo?: number; swing?: number }) => void;
  /** Folded to its header. */
  collapsed?: boolean;
  onCollapsed?: (collapsed: boolean) => void;
  /** Under the editor rather than over it. */
  below?: boolean;
  onSwap?: () => void;
  /** The lanes' width before it is measured; tests have no layout. */
  initialWidth?: number;
}) {
  const root = useRef<HTMLElement>(null);
  const area = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(initialWidth);
  /** Null is fit: how it opens, kept as the window resizes. */
  const [zoomed, setZoomed] = useState<Viewport | null>(null);
  const length = viewLength(timeline);
  const end = songEnd(timeline);

  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    const measure = () => {
      if (el.clientWidth > 0) setWidth(el.clientWidth);
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const fit = useMemo(() => fitViewport(width, length), [width, length]);
  const view = useMemo(
    () => (zoomed ? clampViewport(zoomed, width, length) : fit),
    [zoomed, fit, width, length],
  );

  const zoomBy = useCallback(
    (factor: number, anchorX: number) => {
      setZoomed((z) => {
        const next = zoomAround(z ?? fit, factor, anchorX, width, length);
        // Back out to the whole, it is fit again and follows the window.
        return next.pxPerTick <= fit.pxPerTick ? null : next;
      });
    },
    [fit, width, length],
  );
  useImperativeHandle(
    handle,
    () => ({
      zoomIn: () => zoomBy(ZOOM_STEP, width / 2),
      zoomOut: () => zoomBy(1 / ZOOM_STEP, width / 2),
      fit: () => setZoomed(null),
    }),
    [zoomBy, width],
  );

  // Pinch, Cmd+scroll and the sideways scroll. Native listeners: React's wheel
  // is passive, and the window must not zoom or scroll under them.
  const live = useRef({ view, fit, width, length, zoomBy });
  live.current = { view, fit, width, length, zoomBy };
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const across = (clientX: number) => {
      const left = area.current?.getBoundingClientRect().left ?? 0;
      return Math.min(live.current.width, Math.max(0, clientX - left));
    };
    const onWheel = (e: WheelEvent) => {
      const l = live.current;
      if (e.ctrlKey || e.metaKey) {
        // A trackpad pinch arrives as Ctrl+wheel.
        e.preventDefault();
        const dy = Math.max(-50, Math.min(50, e.deltaY));
        l.zoomBy(Math.exp(-dy * 0.012), across(e.clientX));
        return;
      }
      const sideways = e.shiftKey && e.deltaX === 0 ? e.deltaY : e.deltaX;
      if (sideways !== 0 && (e.shiftKey || Math.abs(e.deltaX) >= Math.abs(e.deltaY))) {
        e.preventDefault();
        setZoomed((z) => z && panBy(z, sideways, l.width, l.length));
      }
    };
    // WebKit's own pinch events, for a webview that sends those instead.
    let base: { view: Viewport; anchor: number } | null = null;
    const onGestureStart = (e: Event) => {
      e.preventDefault();
      base = {
        view: live.current.view,
        anchor: across((e as unknown as { clientX: number }).clientX),
      };
    };
    const onGestureChange = (e: Event) => {
      e.preventDefault();
      const { scale } = e as unknown as { scale: number };
      const l = live.current;
      if (!base || !(scale > 0)) return;
      setZoomed(zoomAround(base.view, scale, base.anchor, l.width, l.length));
    };
    const onGestureEnd = (e: Event) => {
      e.preventDefault();
      base = null;
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    el.addEventListener('gesturestart', onGestureStart);
    el.addEventListener('gesturechange', onGestureChange);
    el.addEventListener('gestureend', onGestureEnd);
    return () => {
      el.removeEventListener('wheel', onWheel);
      el.removeEventListener('gesturestart', onGestureStart);
      el.removeEventListener('gesturechange', onGestureChange);
      el.removeEventListener('gestureend', onGestureEnd);
    };
  }, []);

  // The view pages along when the playhead leaves it. Read from the store's own
  // listener, so nothing renders here until a page turns.
  useEffect(() => {
    let seen = playhead.get();
    return playhead.subscribe(() => {
      const next = playhead.get();
      const l = live.current;
      const paged = pageView(l.view, l.width, l.length, seen, next);
      seen = next;
      if (paged) setZoomed(paged);
    });
  }, [playhead]);

  // Keep the selected track in view when the tracks scroll.
  useEffect(() => {
    root.current?.querySelector(`[data-lane="${selectedTrack}"]`)?.scrollIntoView({
      block: 'nearest',
    });
  }, [selectedTrack]);

  const marks = useMemo(
    () => (ruler === 'bars' ? barMarks(view, width) : secondMarks(view, width, bpm)),
    [ruler, view, width, bpm],
  );

  const gestures = useTimelineGestures({ timeline, drums, view, area, onEdit, onSeek });

  // A press anywhere else gives the focus up, whether or not what was pressed
  // takes it: most controls here don't.
  useEffect(() => {
    const away = (e: Event) => {
      const el = root.current;
      if (el && document.activeElement === el && !el.contains(e.target as Node)) el.blur();
    };
    window.addEventListener('pointerdown', away, true);
    return () => window.removeEventListener('pointerdown', away, true);
  }, []);

  // The selected clip, the track it is on and the pattern it plays.
  let selectedOn = -1;
  let selectedPattern: number | null = null;
  timeline.tracks.forEach((t, i) => {
    const clip = t.clips.find((c) => c.id === timeline.selected);
    if (clip) {
      selectedOn = i;
      selectedPattern = clip.pattern;
    }
  });

  return (
    <section
      ref={root}
      aria-label="Song"
      data-timeline
      tabIndex={-1}
      className="flex min-h-0 flex-col outline-none select-none"
      onPointerDown={() => root.current?.focus({ preventScroll: true })}
      onFocus={() => onFocus?.(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) onFocus?.(false);
      }}
    >
      <PaneHeader
        title="Song"
        what="the song"
        collapsed={collapsed}
        onCollapsed={(next) => onCollapsed?.(next)}
      >
        {onTempoSwing && <TempoSwing tempo={bpm} swing={swing} onChange={onTempoSwing} />}
        <ToggleGroup
          aria-label="Ruler"
          spacing={1.5}
          value={[ruler]}
          onValueChange={(next: unknown[]) => {
            if (next[0] === 'bars' || next[0] === 'seconds') onRuler(next[0]);
          }}
        >
          {(['bars', 'seconds'] as const).map((r) => (
            <ToggleGroupItem
              key={r}
              value={r}
              title={r === 'bars' ? 'Ruler in bars' : 'Ruler in seconds'}
              onMouseDown={(e) => e.preventDefault()}
              className="h-5 min-w-0 rounded-sm px-0 text-[11px] text-muted-foreground hover:bg-transparent data-pressed:bg-transparent data-pressed:text-foreground"
            >
              {r === 'bars' ? 'Bars' : 'Sec'}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        {onSwap && (
          <button
            type="button"
            aria-label="Swap Song and Editor"
            title={below ? 'Put the song above the editor' : 'Put the editor above the song'}
            onMouseDown={(e) => e.preventDefault()}
            onClick={onSwap}
            className="ml-1 rounded-sm p-0.5 text-muted-foreground hover:text-foreground"
          >
            <Icons.ArrowsDownUpIcon size={12} />
          </button>
        )}
      </PaneHeader>
      <div className={collapsed ? 'hidden' : 'flex min-h-0 flex-col pt-3'}>
        <TimelineRuler
          ruler={ruler}
          marks={marks}
          view={view}
          width={width}
          loopStart={timeline.loop_start}
          loopEnd={timeline.loop_end}
          playhead={playhead}
          areaRef={area}
          preview={gestures.preview}
          gestures={gestures.ruler}
        />
        <ClipNotes tracks={timeline.tracks} />
        <div className="min-h-0 overflow-x-hidden overflow-y-auto [scrollbar-width:none]">
          <div data-lanes className={`relative touch-none pt-1 ${CURSORS}`} {...gestures.lanes}>
            {timeline.tracks.map((t, i) => {
              const m = mix[i];
              return (
                <TimelineLane
                  // Tracks cross by place, as the tracker's do.
                  // biome-ignore lint/suspicious/noArrayIndexKey: a lane is its place
                  key={i}
                  index={i}
                  name={names[i] ?? `Track ${i + 1}`}
                  track={t}
                  view={view}
                  width={width}
                  repeats={repeats}
                  selected={i === selectedTrack}
                  selectedClip={i === selectedOn ? timeline.selected : null}
                  linkedPattern={i === selectedOn ? selectedPattern : null}
                  mute={m?.mute ?? false}
                  solo={m?.solo ?? false}
                  heardMute={m?.heard_mute ?? false}
                  heardSolo={m?.heard_solo ?? false}
                  heard={audible(mix, i)}
                  actions={actions}
                />
              );
            })}
            {end > 0 && xOf(end, view) >= 0 && xOf(end, view) <= width && (
              <div
                data-song-end
                aria-hidden
                className="pointer-events-none absolute top-0 bottom-0 w-px bg-foreground/25"
                style={{ left: HEADER_W + xOf(end, view) }}
              />
            )}
            <TimelineGhost store={gestures.preview} view={view} width={width} />
            <LanePlayhead store={playhead} view={view} width={width} />
          </div>
        </div>
      </div>
    </section>
  );
});

/** The line down every lane. It subscribes itself, so no lane renders while it moves. */
function LanePlayhead({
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
    <div
      data-playhead
      aria-hidden
      className="pointer-events-none absolute top-0 bottom-0 w-px bg-primary"
      style={{ left: HEADER_W + x }}
    />
  );
}

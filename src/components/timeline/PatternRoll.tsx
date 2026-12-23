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
  useSyncExternalStore,
} from 'react';
import {
  editNotes,
  type NoteEdit,
  type RollNote,
  type RollNotes,
  rollNotes,
  type TimelineClip,
} from '@/audio';
import { noteName } from '@/lib/notes';
import { createStore, type PlayheadStore } from './playhead';
import {
  cutAt,
  type Gesture,
  heldFor,
  PITCH_RANGE,
  type Preview,
  pitchAt,
  previewOf,
  ROW,
  ROWS,
  rollMaxZoom,
  yOf,
} from './rollMath';
import { BAR_TICKS, PPQ, TICKS_PER_STEP } from './timelineMath';

/** The column of note names, and the row of bar numbers. */
const KEY_W = 44;
const RULER_H = 16;
/** A drag of fewer pixels is a click. */
const CLICK_PX = 3;
/** The right end of a note that stretches it. */
const EDGE_PX = 6;
/** The bars an opening roll shows, if the pattern has that many. */
const OPEN_BARS = 4;
const BEAT = PPQ;
const PITCHES = Array.from({ length: ROWS }, (_, i) => PITCH_RANGE - i);

/** What the menus can do to the roll while it has the focus. */
export interface RollHandle {
  deleteNote: () => void;
  zoomIn: () => void;
  zoomOut: () => void;
  fit: () => void;
}

/** Whether the roll has the focus, and a note selected with it. */
export type RollFocus = 'note' | 'empty' | null;

const isBlack = (midi: number) => [1, 3, 6, 8, 10].includes(((midi % 12) + 12) % 12);

/**
 * A melody pattern as a roll (epic 64, story k): pitch up, time across, one
 * note at a time. A click adds a note, a drag moves or stretches one, and each
 * is one edit, sent on release. The notes are read from Rust whenever the
 * tracker is; only those in view are drawn.
 */
export function PatternRoll({
  pattern,
  version,
  clips,
  playhead,
  root,
  onEdited,
  onError,
  onFocusChange,
  ref,
  initialWidth = 800,
}: {
  pattern: number;
  /** Changes whenever the document may have: the notes are read again. */
  version: unknown;
  /** The clips that play this pattern, for where the playhead is in it. */
  clips: TimelineClip[];
  playhead: PlayheadStore;
  /** The material's root as a MIDI number, to name the rows by. */
  root: number | null;
  /** After an edit, for what else shows the pattern. */
  onEdited: () => void;
  onError: (message: string) => void;
  onFocusChange?: (focus: RollFocus) => void;
  ref?: Ref<RollHandle>;
  /** The width before it is measured; tests have no layout. */
  initialWidth?: number;
}) {
  const [held, setHeld] = useState<{ of: number; roll: RollNotes } | null>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [dragging, setDragging] = useState<number | null>(null);
  const [focused, setFocused] = useState(false);
  const [width, setWidth] = useState(initialWidth);
  /** Pixels a tick; null is how it opens. */
  const [zoomed, setZoomed] = useState<number | null>(null);
  const roll = held?.of === pattern ? held.roll : null;
  const length = roll?.length ?? BAR_TICKS;
  // A note held past the pattern's end is drawn whole, on to its beat.
  const extent = useMemo(() => {
    let end = length;
    for (const n of roll?.notes ?? NONE) end = Math.max(end, n.start + heldFor(n));
    return end > length ? Math.ceil(end / BEAT) * BEAT : length;
  }, [roll, length]);
  const fit = width / extent;
  const ppt = Math.max(fit, zoomed ?? width / Math.min(extent, OPEN_BARS * BAR_TICKS));

  const scroller = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const preview = useMemo(() => createStore<Preview | null>(null), []);
  const seq = useRef(0);
  /** An edit on its way: nothing else is sent until it is back. */
  const busy = useRef(false);

  const read = useCallback(async () => {
    const mine = ++seq.current;
    const next = await rollNotes(pattern);
    if (mine === seq.current) setHeld({ of: pattern, roll: next });
  }, [pattern]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` is what says to read again
  useEffect(() => {
    // A pattern that has just gone reads as nothing; the editor is leaving it.
    read().catch(() => {});
  }, [read, version]);

  const note = roll?.notes.find((n) => n.id === selected) ?? null;
  const picked = note?.id ?? null;

  const send = useCallback(
    async (edit: NoteEdit) => {
      if (busy.current) return;
      busy.current = true;
      try {
        const id = await editNotes(pattern, edit);
        await read();
        setSelected(id);
        onEdited();
      } catch (e) {
        onError(String(e));
        await read().catch(() => {});
      } finally {
        busy.current = false;
        preview.set(null);
        setDragging(null);
      }
    },
    [pattern, read, preview, onEdited, onError],
  );

  // -- the view ------------------------------------------------------------------------------------

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => {
      if (el.clientWidth > KEY_W) setWidth(el.clientWidth - KEY_W);
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Opening on a pattern, its notes are in the middle of what shows, or the sample's pitch.
  const centred = useRef<number | null>(null);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !roll || centred.current === pattern) return;
    centred.current = pattern;
    const pitches = roll.notes.map((n) => n.pitch).sort((a, b) => a - b);
    const mid = pitches.length ? (pitches[0] + pitches[pitches.length - 1]) / 2 : 0;
    el.scrollTop = Math.max(0, yOf(mid) + ROW / 2 - (el.clientHeight - RULER_H) / 2);
    el.scrollLeft = 0;
  }, [roll, pattern]);

  /** The stretch of the pattern that is drawn: the screen's width, and one either side. */
  const [page, setPage] = useState(0);
  const onScroll = () => {
    const el = scroller.current;
    if (el) setPage(Math.floor(el.scrollLeft / width));
  };
  const from = ((page - 1) * width) / ppt;
  const to = ((page + 2) * width) / ppt;

  const anchor = useRef<number | null>(null);
  const zoomBy = useCallback(
    (factor: number, x?: number) => {
      const el = scroller.current;
      const at = x ?? width / 2;
      const next = Math.max(fit, Math.min(rollMaxZoom(width), ppt * factor));
      if (el) anchor.current = ((el.scrollLeft + at) / ppt) * next - at;
      setZoomed(next);
    },
    [ppt, fit, width],
  );
  // The tick under the pointer stays there, once the new width is laid out.
  // biome-ignore lint/correctness/useExhaustiveDependencies: run after each zoom
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || anchor.current === null) return;
    el.scrollLeft = Math.max(0, anchor.current);
    anchor.current = null;
    setPage(Math.floor(el.scrollLeft / width));
  }, [ppt]);

  // Pinch and Cmd+scroll; a plain scroll is the webview's own. Native listeners,
  // or the window would zoom under them.
  const live = useRef(zoomBy);
  live.current = zoomBy;
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const across = (clientX: number) =>
      Math.max(0, clientX - el.getBoundingClientRect().left - KEY_W);
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const dy = Math.max(-50, Math.min(50, e.deltaY));
      live.current(Math.exp(-dy * 0.012), across(e.clientX));
    };
    let last = 1;
    const onGesture = (e: Event) => {
      e.preventDefault();
      const { scale, clientX } = e as unknown as { scale: number; clientX: number };
      if (e.type === 'gesturechange' && scale > 0) live.current(scale / last, across(clientX));
      last = e.type === 'gesturechange' && scale > 0 ? scale : 1;
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    const gestures = ['gesturestart', 'gesturechange', 'gestureend'];
    for (const g of gestures) el.addEventListener(g, onGesture);
    return () => {
      el.removeEventListener('wheel', onWheel);
      for (const g of gestures) el.removeEventListener(g, onGesture);
    };
  }, []);

  useImperativeHandle(
    ref,
    () => ({
      deleteNote: () => {
        if (picked !== null) void send({ op: 'delete', note: picked });
      },
      zoomIn: () => zoomBy(1.6),
      zoomOut: () => zoomBy(1 / 1.6),
      fit: () => {
        if (scroller.current) scroller.current.scrollLeft = 0;
        setPage(0);
        setZoomed(fit);
      },
    }),
    [picked, send, zoomBy, fit],
  );

  const focus: RollFocus = focused ? (picked === null ? 'empty' : 'note') : null;
  const report = useRef(onFocusChange);
  report.current = onFocusChange;
  useEffect(() => report.current?.(focus), [focus]);
  useEffect(() => () => report.current?.(null), []);

  // -- gestures ------------------------------------------------------------------------------------

  /** Ends the press under way without an edit; none while there is none. */
  const cancel = useRef<(() => void) | null>(null);
  useEffect(() => () => cancel.current?.(), []);

  const press = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !roll || busy.current || cancel.current) return;
    const el = grid.current;
    if (!el) return;
    e.preventDefault();
    scroller.current?.focus({ preventScroll: true });
    // Measured as the pointer moves: a scroll in the middle of a drag moves the grid.
    const over = (p: { clientX: number; clientY: number }) => {
      const r = el.getBoundingClientRect();
      return { tick: (p.clientX - r.left) / ppt, pitch: pitchAt(p.clientY - r.top) };
    };
    const at = over(e);
    const mark = (e.target as HTMLElement).closest<HTMLElement>('[data-note]');
    const target = mark ? roll.notes.find((n) => n.id === Number(mark.dataset.note)) : undefined;
    let gesture: Gesture;
    if (target) {
      const w = heldFor(target) * ppt;
      const fromEnd = (target.start + heldFor(target) - at.tick) * ppt;
      const kind = fromEnd <= Math.min(EDGE_PX, w / 3) ? 'resize' : 'move';
      gesture = { kind, note: target, ...at };
      setSelected(target.id);
    } else if (at.tick >= roll.length) {
      setSelected(null);
      return;
    } else {
      gesture = { kind: 'add', ...at };
      setSelected(null);
    }
    const [x0, y0, id] = [e.clientX, e.clientY, e.pointerId];
    let moved = false;
    const now = (p: PointerEvent) => {
      const q = over(p);
      return previewOf(gesture, q.tick, q.pitch, roll.length, p.metaKey || p.ctrlKey);
    };
    const end = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onCancel);
      window.removeEventListener('keydown', onKey, true);
      cancel.current = null;
    };
    const onMove = (p: PointerEvent) => {
      if (p.pointerId !== id) return;
      if (!moved && Math.hypot(p.clientX - x0, p.clientY - y0) < CLICK_PX) return;
      if (!moved) {
        moved = true;
        el.setPointerCapture?.(id);
        if (target) setDragging(target.id);
      }
      preview.set(now(p));
    };
    const onUp = (p: PointerEvent) => {
      if (p.pointerId !== id) return;
      end();
      // A click on empty space adds a step's note; on a note, only selects it.
      const free = p.metaKey || p.ctrlKey;
      const made = moved
        ? now(p)
        : gesture.kind === 'add'
          ? previewOf(gesture, gesture.tick, gesture.pitch, roll.length, free)
          : null;
      if (made?.edit) {
        preview.set(made);
        void send(made.edit);
      } else {
        preview.set(null);
        setDragging(null);
      }
    };
    const onCancel = () => {
      end();
      preview.set(null);
      setDragging(null);
    };
    const onKey = (k: KeyboardEvent) => {
      if (k.key !== 'Escape') return;
      k.preventDefault();
      k.stopPropagation();
      onCancel();
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onCancel);
    window.addEventListener('keydown', onKey, true);
    cancel.current = onCancel;
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey || !note) return;
    const take = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    if (e.key === 'Delete' || e.key === 'Backspace') {
      take();
      void send({ op: 'delete', note: note.id });
    } else if (e.key === 'Escape') {
      take();
      setSelected(null);
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      take();
      const by = (e.key === 'ArrowUp' ? 1 : -1) * (e.shiftKey ? 12 : 1);
      const pitch = Math.max(-PITCH_RANGE, Math.min(PITCH_RANGE, note.pitch + by));
      if (pitch !== note.pitch) {
        void send({ op: 'move', note: note.id, start: note.start, pitch });
      }
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      take();
      // To the next sixteenth that way, so an off-grid note lands on the grid.
      const k = note.start / TICKS_PER_STEP;
      const step = e.key === 'ArrowLeft' ? Math.ceil(k) - 1 : Math.floor(k) + 1;
      const start = step * TICKS_PER_STEP;
      if (start >= 0 && start < length) {
        void send({ op: 'move', note: note.id, start, pitch: note.pitch });
      }
    }
  };

  const across = extent * ppt;
  return (
    <div
      ref={scroller}
      role="application"
      aria-label="Note roll"
      data-roll
      // biome-ignore lint/a11y/noNoninteractiveTabindex: it takes keys while a note is selected
      tabIndex={0}
      onScroll={onScroll}
      onKeyDown={onKeyDown}
      onFocus={() => setFocused(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setFocused(false);
      }}
      // No taller than its pitches: nothing is below the lowest.
      style={{ maxHeight: RULER_H + ROWS * ROW + 2 }}
      className="relative min-h-0 flex-1 overflow-auto rounded-sm border border-border bg-background outline-none select-none focus-visible:ring-1 focus-visible:ring-ring"
    >
      <div className="relative" style={{ width: KEY_W + across, height: RULER_H + ROWS * ROW }}>
        <div
          className="sticky top-0 z-30 flex border-b border-border bg-card"
          style={{ height: RULER_H }}
        >
          <div
            className="sticky left-0 z-10 shrink-0 border-r border-border bg-card"
            style={{ width: KEY_W }}
          />
          <BarNumbers ppt={ppt} length={length} from={from} to={to} />
        </div>
        <div className="flex">
          <Keys root={root} />
          <div
            ref={grid}
            data-grid
            onPointerDown={press}
            className="relative shrink-0 cursor-crosshair touch-none"
            style={{ width: across, height: ROWS * ROW }}
          >
            <Rows root={root} />
            {extent > length && (
              <div
                data-past-end
                aria-hidden
                className="absolute inset-y-0 right-0 border-l border-muted-foreground bg-background/60"
                style={{ left: length * ppt }}
              />
            )}
            <Lines ppt={ppt} length={extent} from={from} to={to} />
            <Notes
              notes={roll?.notes ?? NONE}
              ppt={ppt}
              from={from}
              to={to}
              selected={picked}
              dragging={dragging}
            />
            <Ghost store={preview} ppt={ppt} />
            <Playhead store={playhead} clips={clips} length={length} ppt={ppt} />
          </div>
        </div>
      </div>
    </div>
  );
}

const NONE: RollNote[] = [];

/** The note names down the left, staying there as the time scrolls. */
const Keys = memo(function Keys({ root }: { root: number | null }) {
  return (
    <div
      aria-hidden
      className="sticky left-0 z-20 shrink-0 border-r border-border bg-card"
      style={{ width: KEY_W }}
    >
      {PITCHES.map((p) => {
        const midi = root === null ? null : root + p;
        const strong = midi === null ? p % 12 === 0 : midi % 12 === 0;
        return (
          <div
            key={p}
            className={`truncate pr-1 text-right font-mono text-[10px] ${
              midi !== null && isBlack(midi) ? 'bg-muted' : ''
            } ${strong ? 'text-foreground' : 'text-muted-foreground'}`}
            style={{ height: ROW, lineHeight: `${ROW}px` }}
          >
            {midi === null ? (p > 0 ? `+${p}` : p) : noteName(midi)}
          </div>
        );
      })}
    </div>
  );
});

const Rows = memo(function Rows({ root }: { root: number | null }) {
  return PITCHES.map((p) => (
    <div
      key={p}
      aria-hidden
      className={`absolute inset-x-0 border-b border-border/40 ${
        (root === null ? p % 12 === 0 : isBlack(root + p)) ? 'bg-muted/50' : ''
      }`}
      style={{ top: yOf(p), height: ROW }}
    />
  ));
});

/** The ticks of `every` that are in `from`..`to`. */
function ticks(every: number, length: number, from: number, to: number): number[] {
  const out: number[] = [];
  const last = Math.min(length, to);
  for (let t = Math.max(0, Math.ceil(from / every) * every); t <= last; t += every) out.push(t);
  return out;
}

/** Bar, beat and, close enough in, sixteenth lines. */
const Lines = memo(function Lines({
  ppt,
  length,
  from,
  to,
}: {
  ppt: number;
  length: number;
  from: number;
  to: number;
}) {
  const every = TICKS_PER_STEP * ppt >= 16 ? TICKS_PER_STEP : BEAT * ppt >= 12 ? BEAT : BAR_TICKS;
  return ticks(every, length, from, to).map((t) => (
    <div
      key={t}
      aria-hidden
      className={`absolute inset-y-0 w-px ${
        t % BAR_TICKS === 0
          ? 'bg-muted-foreground/50'
          : t % BEAT === 0
            ? 'bg-border'
            : 'bg-border/40'
      }`}
      style={{ left: t * ppt }}
    />
  ));
});

const BarNumbers = memo(function BarNumbers({
  ppt,
  length,
  from,
  to,
}: {
  ppt: number;
  length: number;
  from: number;
  to: number;
}) {
  // Every bar while the numbers have room, then every fourth or sixteenth.
  const every = [1, 2, 4, 8, 16, 32].find((n) => n * BAR_TICKS * ppt >= 28) ?? 64;
  return (
    <div className="relative shrink-0" style={{ width: length * ppt }}>
      {ticks(every * BAR_TICKS, length - 1, from, to).map((t) => (
        <span
          key={t}
          className="absolute top-0 border-l border-muted-foreground/50 pl-1 font-mono text-[10px] leading-4 text-muted-foreground"
          style={{ left: t * ppt }}
        >
          {t / BAR_TICKS + 1}
        </span>
      ))}
    </div>
  );
});

const Notes = memo(function Notes({
  notes,
  ppt,
  from,
  to,
  selected,
  dragging,
}: {
  notes: RollNote[];
  ppt: number;
  from: number;
  to: number;
  selected: number | null;
  dragging: number | null;
}) {
  const cuts = useMemo(() => cutAt(notes), [notes]);
  return notes
    .filter((n) => n.start < to && n.start + heldFor(n) > from)
    .map((n) => {
      const w = Math.max(3, heldFor(n) * ppt - 1);
      const cut = cuts.get(n.id);
      return (
        <div
          key={n.id}
          data-note={n.id}
          data-selected={n.id === selected || undefined}
          className={`absolute overflow-hidden rounded-[2px] border border-primary ${
            n.id === selected
              ? 'z-10 shadow-[0_0_0_1px_var(--background),0_0_0_3px_var(--foreground)]'
              : ''
          } ${n.id === dragging ? 'opacity-30' : ''}`}
          style={{ left: n.start * ppt, top: yOf(n.pitch) + 1, width: w, height: ROW - 2 }}
        >
          <div className="absolute inset-0 bg-primary" style={{ opacity: fill(n.velocity) }} />
          {/* The part a later note takes over: held, and not heard. */}
          {cut !== undefined && (
            <div
              data-cut
              className="absolute inset-y-0 right-0 bg-background/70"
              style={{ left: (cut - n.start) * ppt }}
            />
          )}
          {w > EDGE_PX * 2 && <div className="absolute inset-y-0 right-0 w-1.5 cursor-ew-resize" />}
          <div className="absolute inset-y-0 left-0 right-1.5 cursor-grab" />
        </div>
      );
    });
});

const fill = (velocity: number) => 0.35 + 0.65 * (velocity / 127);

/** The note under the hand, and the time it would take over in every row. */
function Ghost({
  store,
  ppt,
}: {
  store: ReturnType<typeof createStore<Preview | null>>;
  ppt: number;
}) {
  const at = useSyncExternalStore(store.subscribe, store.get, store.get);
  if (!at) return null;
  const left = at.start * ppt;
  const w = Math.max(3, heldFor(at) * ppt - 1);
  return (
    <>
      <div
        aria-hidden
        className="pointer-events-none absolute inset-y-0 z-10 bg-foreground/10"
        style={{ left, width: w }}
      />
      <div
        data-ghost
        data-start={at.start}
        data-length={at.length}
        data-pitch={at.pitch}
        className="pointer-events-none absolute z-20 rounded-[2px] border border-foreground bg-primary"
        style={{ left, top: yOf(at.pitch) + 1, width: w, height: ROW - 2 }}
      />
    </>
  );
}

/**
 * Where the pattern is sounding: the song's position within the first clip of
 * it that covers it. Only this renders as it moves.
 */
function Playhead({
  store,
  clips,
  length,
  ppt,
}: {
  store: PlayheadStore;
  clips: TimelineClip[];
  length: number;
  ppt: number;
}) {
  const at = useSyncExternalStore(store.subscribe, store.get, store.get);
  const clip = clips.find((c) => at >= c.start && at < c.start + c.length);
  if (!clip) return null;
  return (
    <div
      data-playhead
      aria-hidden
      className="pointer-events-none absolute inset-y-0 z-20 w-px bg-foreground"
      style={{ left: ((at - clip.start + clip.offset) % length) * ppt }}
    />
  );
}

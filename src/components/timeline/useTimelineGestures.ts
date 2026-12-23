import {
  type MouseEvent,
  type PointerEvent,
  type RefObject,
  useEffect,
  useMemo,
  useRef,
} from 'react';
import type { ClipEdit, Timeline } from '@/audio';
import {
  barFloor,
  CLICK_PX,
  drag,
  type Gesture,
  hitClip,
  hitLoop,
  laneAt,
  type Preview,
  SONG_END,
  stillThere,
} from './gestures';
import { createStore } from './playhead';
import { BAR_TICKS, tickAt, type Viewport } from './timelineMath';

type Surface = 'lanes' | 'ruler';

interface Held {
  g: Gesture;
  surface: Surface;
  el: HTMLElement;
  pointerId: number;
  x: number;
  y: number;
  last: { x: number; y: number; alt: boolean };
  moved: boolean;
  cancelled: boolean;
  edit: ClipEdit | null;
  stop: () => void;
}

/**
 * The pointer on the lanes and the ruler. A press that stays within a click is
 * left to the click; a drag shows its ghost through `preview`, so no lane
 * renders, and sends one edit on release. Escape, a lost pointer, or the held
 * clip changing underneath sends none. What the pointer would do is written to
 * the surface's `data-cursor`.
 */
export function useTimelineGestures(props: {
  timeline: Timeline;
  drums: boolean[];
  view: Viewport;
  /** The scale's box: its left edge is tick `view.start`. */
  area: RefObject<HTMLDivElement | null>;
  onEdit?: (edit: ClipEdit) => void;
  onSeek?: (tick: number) => void;
}) {
  const live = useRef(props);
  live.current = props;
  const held = useRef<Held | null>(null);
  /** Set after a drag, so the click that follows it selects nothing. */
  const swallow = useRef(false);
  const hover = useRef<{ el: HTMLElement; surface: Surface; x: number; y: number } | null>(null);
  const preview = useMemo(() => createStore<Preview | null>(null), []);

  const api = useMemo(() => {
    /** The pointer against the scale and the lanes. */
    const place = (el: HTMLElement, clientX: number, clientY: number) => {
      const { area, view, timeline } = live.current;
      const x = clientX - (area.current?.getBoundingClientRect().left ?? 0);
      const track = laneAt(clientY - el.getBoundingClientRect().top, timeline.tracks.length);
      return { x, track, tick: Math.min(SONG_END, Math.max(0, tickAt(x, view))) };
    };

    /** What a press here would take hold of. */
    const grab = (surface: Surface, el: HTMLElement, cx: number, cy: number): Gesture | null => {
      const { timeline, view } = live.current;
      const { x, track, tick } = place(el, cx, cy);
      if (x < 0) return null;
      if (surface === 'ruler') {
        const end = hitLoop(timeline, x, view);
        return end ? { kind: end } : { kind: 'loop', anchor: tick };
      }
      const y = cy - el.getBoundingClientRect().top;
      if (y < 0 || !timeline.tracks[track]) return null;
      const hit = hitClip(timeline.tracks[track].clips, tick, view.pxPerTick);
      return hit
        ? { kind: hit.edge, track, clip: hit.clip, grab: tick }
        : { kind: 'add', track, anchor: tick };
    };

    const showHover = (alt: boolean) => {
      const h = hover.current;
      if (!h || held.current) return;
      const g = grab(h.surface, h.el, h.x, h.y);
      h.el.dataset.cursor = !g
        ? ''
        : g.kind === 'start' || g.kind === 'end' || g.kind.startsWith('loop-')
          ? 'resize'
          : g.kind === 'body'
            ? alt
              ? 'copy'
              : 'move'
            : g.kind === 'add'
              ? 'draw'
              : '';
    };

    const update = () => {
      const h = held.current;
      if (!h?.moved || h.cancelled) return;
      const { timeline, drums } = live.current;
      const { track, tick } = place(h.el, h.last.x, h.last.y);
      const next = drag(h.g, { tick, track, alt: h.last.alt }, timeline, drums);
      h.edit = next.edit;
      preview.set(next.preview);
      const g = next.preview.ghost;
      h.el.dataset.cursor = g?.refused
        ? 'refused'
        : h.g.kind === 'body'
          ? g?.copy
            ? 'copy'
            : 'moving'
          : h.g.kind === 'add'
            ? 'draw'
            : h.g.kind === 'loop'
              ? ''
              : 'resize';
    };

    const cancel = () => {
      const h = held.current;
      if (!h) return;
      h.cancelled = true;
      h.edit = null;
      h.el.dataset.cursor = '';
      preview.set(null);
    };

    const release = () => {
      held.current?.stop();
      held.current = null;
      preview.set(null);
    };

    const down = (surface: Surface) => (e: PointerEvent<HTMLElement>) => {
      swallow.current = false;
      if (e.button !== 0 || e.ctrlKey || held.current) return;
      // Not a press in a lane name's menu, which reaches here through React.
      if (!e.currentTarget.contains(e.target as Node)) return;
      const el = e.currentTarget;
      const g = grab(surface, el, e.clientX, e.clientY);
      if (!g) return;

      const follow = (ev: globalThis.PointerEvent) => {
        const h = held.current;
        if (!h) return;
        h.last = { x: ev.clientX, y: ev.clientY, alt: ev.altKey };
        if (!h.moved) {
          if (Math.hypot(ev.clientX - h.x, ev.clientY - h.y) <= CLICK_PX) return;
          h.moved = true;
          // Taken only now: a capture at the press would take the click away.
          try {
            h.el.setPointerCapture(h.pointerId);
          } catch {
            // The pointer is already gone; the window still hears it.
          }
        }
        update();
      };
      const onMove = (ev: globalThis.PointerEvent) => {
        if (ev.pointerId !== held.current?.pointerId) return;
        // The release went missing.
        if (ev.buttons === 0) release();
        else follow(ev);
      };
      const onUp = (ev: globalThis.PointerEvent) => {
        const h = held.current;
        if (!h || ev.pointerId !== h.pointerId) return;
        follow(ev);
        const { moved, cancelled, edit } = h;
        release();
        swallow.current = moved || cancelled;
        if (cancelled) return;
        if (moved) {
          if (edit) live.current.onEdit?.(edit);
        } else if (h.surface === 'ruler') {
          const { tick } = place(h.el, h.x, h.y);
          live.current.onSeek?.(Math.min(barFloor(tick), SONG_END - BAR_TICKS));
        }
      };
      const onLost = (ev: globalThis.PointerEvent) => {
        if (ev.pointerId === held.current?.pointerId) release();
      };
      const onKey = (ev: KeyboardEvent) => {
        const h = held.current;
        if (!h) return;
        if (ev.key === 'Escape' && ev.type === 'keydown') {
          // The window's own Escape (deselect) is not meant here.
          ev.preventDefault();
          ev.stopPropagation();
          cancel();
        } else if (ev.key === 'Alt') {
          h.last.alt = ev.type === 'keydown';
          update();
        }
      };
      const on = window.addEventListener.bind(window);
      const off = window.removeEventListener.bind(window);
      on('pointermove', onMove);
      on('pointerup', onUp);
      on('pointercancel', onLost);
      on('keydown', onKey, true);
      on('keyup', onKey, true);
      on('blur', release);
      held.current = {
        g,
        surface,
        el,
        pointerId: e.pointerId,
        x: e.clientX,
        y: e.clientY,
        last: { x: e.clientX, y: e.clientY, alt: e.altKey },
        moved: false,
        cancelled: false,
        edit: null,
        stop: () => {
          off('pointermove', onMove);
          off('pointerup', onUp);
          off('pointercancel', onLost);
          off('keydown', onKey, true);
          off('keyup', onKey, true);
          off('blur', release);
          el.dataset.cursor = '';
        },
      };
    };

    const surface = (name: Surface) => ({
      onPointerDown: down(name),
      onPointerMove: (e: PointerEvent<HTMLElement>) => {
        hover.current = { el: e.currentTarget, surface: name, x: e.clientX, y: e.clientY };
        showHover(e.altKey);
      },
      onPointerLeave: () => {
        hover.current = null;
      },
      onClickCapture: (e: MouseEvent) => {
        if (!swallow.current) return;
        swallow.current = false;
        e.preventDefault();
        e.stopPropagation();
      },
    });

    return {
      cancel,
      release,
      update,
      showHover,
      ruler: surface('ruler'),
      lanes: {
        ...surface('lanes'),
        onDoubleClick: (e: MouseEvent<HTMLElement>) => {
          const g = grab('lanes', e.currentTarget, e.clientX, e.clientY);
          if (g?.kind !== 'add') return;
          const start = Math.min(barFloor(g.anchor), SONG_END - BAR_TICKS);
          live.current.onEdit?.({ op: 'add', track: g.track, start, length: BAR_TICKS });
        },
      },
    };
  }, [preview]);

  // The timeline or the view changed under a drag: drop it if what it holds is
  // gone or different (an undo gives clips new ids), else draw it again.
  const { timeline, view } = props;
  // biome-ignore lint/correctness/useExhaustiveDependencies: the view moves the ghost
  useEffect(() => {
    const h = held.current;
    if (!h) return;
    if (stillThere(h.g, timeline)) api.update();
    else api.cancel();
  }, [timeline, view, api]);

  // Option pressed or let go over a clip changes what a drag would do.
  useEffect(() => {
    const onAlt = (e: KeyboardEvent) => {
      if (e.key === 'Alt') api.showHover(e.type === 'keydown');
    };
    window.addEventListener('keydown', onAlt);
    window.addEventListener('keyup', onAlt);
    return () => {
      window.removeEventListener('keydown', onAlt);
      window.removeEventListener('keyup', onAlt);
      api.release();
    };
  }, [api]);

  return { preview, lanes: api.lanes, ruler: api.ruler };
}

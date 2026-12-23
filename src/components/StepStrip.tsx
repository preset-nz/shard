import { listen } from '@tauri-apps/api/event';
import { type KeyboardEvent, type ReactNode, useEffect, useRef, useState } from 'react';
import {
  type Kit,
  type MaterialView,
  patternNotes,
  type Step,
  type Track,
  type Tracker,
  type TrackerEdit,
  trackName,
} from '@/audio';
import { LanePlays } from '@/components/LanePlays';
import { noteName } from '@/lib/notes';

/** Steps in a bar: the strip is drawn a bar to a row. */
const BAR = 16;
/** The steps sent at a time: a page of the pattern. `STEPS` in Rust. */
const STEPS = 64;

/**
 * The selected clip's steps, under its heading (`PatternEditor`): the tracker,
 * the level above the patch (Georg, 2026-09-14). One button per sixteenth,
 * sixteen to the column's width, the step playing ringed. A shorter pattern
 * keeps a sixteenth's width, so four steps read as one beat, and a longer one
 * is drawn a bar to a row, four bars at a time (`Track.first`).
 *
 * Shortening a track keeps the steps past its new end, so lengthening it
 * again gives them back. They cannot be seen or reached while hidden, so the
 * strip says when there are some.
 *
 * Every change hands the whole tracker up; App shows it at once and Rust
 * answers with it brought into range.
 *
 * A drums track (epic 28, story d) shows its grid, a row per lane,
 * instead of steps (`DrumsStrip`), and a melody track no longer shows the
 * drums under it.
 */
export function StepStrip(props: StripProps) {
  const track = props.tracker.tracks[props.index] ?? props.tracker.tracks[0];
  return track?.drums ? <DrumsStrip {...props} kit={track.drums} /> : <MelodyStrip {...props} />;
}

interface StripProps {
  tracker: Tracker;
  /** Shows the page of the pattern that holds step `first`. */
  onPage: (first: number) => void;
  /** The track shown and edited, by its place. */
  index: number;
  /** The step that track is playing, from zero, or -1. */
  step: number;
  /** The Sample material's root note, a MIDI number, so pitches show as names. */
  root: number | null;
  /** The pool, for a drums lane's *Plays* picker. */
  materials: MaterialView[];
  /** A drums lane, by place, now plays a drum, or `material` and this material. */
  onLanePlays: (lane: number, kind: string, material: number | null) => void;
  onChange: (next: Tracker) => void;
  /** A drums track's lane selection and renaming, which the Track menu acts on. */
  lanes: LaneUi;
  /** A whole-pattern edit on this track: clear, paste or repeat a bar, rotate, transpose. */
  onEdit: (edit: TrackerEdit) => void;
}

/** Which lane of the shown drums track is selected, and whether its name is being edited. */
export interface LaneUi {
  selected: number | null;
  renaming: boolean;
  onSelect: (lane: number) => void;
  onRenameStart: (lane: number) => void;
  /** The new name, or null when Escape cancelled. */
  onRename: (lane: number, name: string | null) => void;
  /** Backspace on a lane's name: Remove Lane, as Edit › Delete is. */
  onRemove: (lane: number) => void;
}

/** Replaces track `index` of `tracker` with `change` applied. */
const withTrack = (tracker: Tracker, index: number, change: Partial<Track>): Tracker => ({
  ...tracker,
  tracks: tracker.tracks.map((t, i) => (i === index ? { ...t, ...change } : t)),
});

/** A drums track's grid. Its switch, fader, Tune and Decay are its card. */
function DrumsStrip({
  tracker,
  index,
  step,
  materials,
  onLanePlays,
  onChange,
  onPage,
  lanes,
  kit,
}: StripProps & { kit: Kit }) {
  const track = tracker.tracks[index];
  const offGrid = useOffGridHits(track.pattern, tracker);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: keys bubble up from the focusable cells
    <div
      className="text-xs text-muted-foreground"
      onKeyDown={(e) => {
        if (turnPage(e.key, track, onPage)) e.preventDefault();
      }}
    >
      <KitGrid
        offGrid={offGrid}
        kit={kit}
        first={track.first}
        length={track.length}
        name={trackName(tracker.tracks, index)}
        step={step}
        lanes={lanes}
        materials={materials}
        onLanePlays={onLanePlays}
        onChange={(drums) => onChange(withTrack(tracker, index, { drums }))}
      />
    </div>
  );
}

/** How far off a sixteenth a hit is still its step's. `REACH` in Rust. */
const REACH = 48;
const STEP_TICKS = 240;

/**
 * Each lane's hits that no step shows, in ticks: read from the pattern's notes
 * whenever the tracker is. They are drawn, and the grid doesn't move them.
 */
function useOffGridHits(pattern: number | null | undefined, tracker: Tracker): number[][] {
  const [hits, setHits] = useState<number[][]>([]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new tracker says to read again
  useEffect(() => {
    let gone = false;
    const read = async () => {
      if (pattern === null || pattern === undefined) return [];
      const { notes, lanes } = await patternNotes(pattern);
      const out: number[][] = Array.from({ length: lanes }, () => []);
      for (const [start, , , lane] of notes) {
        const off = Math.abs(start - Math.round(start / STEP_TICKS) * STEP_TICKS);
        if (off > REACH) out[lane]?.push(start);
      }
      return out;
    };
    read().then(
      (next) => {
        if (!gone) setHits(next);
      },
      () => {},
    );
    return () => {
      gone = true;
    };
  }, [pattern, tracker]);
  return hits;
}

/** Page Up and Page Down turn a long pattern four bars at a time. */
function turnPage(key: string, track: Track, onPage: (first: number) => void): boolean {
  const by = key === 'PageDown' ? STEPS : key === 'PageUp' ? -STEPS : 0;
  if (by === 0 || track.length <= STEPS) return false;
  const next = track.first + by;
  if (next >= 0 && next < track.length) onPage(next);
  return true;
}

/** The steps of the page shown: four bars at most. */
const shownSteps = (first: number, length: number) => Math.max(0, Math.min(STEPS, length - first));

/** A cell's place in its row: a beat's gap before every fourth. */
const beat = (k: number) => (k > 0 && k % 4 === 0 ? 'ml-1' : '');

/** Holds the columns a bar shorter than sixteen steps doesn't have. */
function Rest({ from }: { from: number }) {
  return Array.from({ length: BAR - from }, (_, k) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: a column is its place
    <span key={from + k} aria-hidden className={`min-w-0 flex-1 ${beat(from + k)}`} />
  ));
}

/** The step numbers on the beats, under the grid. */
function StepNumbers({ label }: { label: string }) {
  return (
    <div aria-hidden className="flex items-center gap-1 font-mono text-[10px] tabular-nums">
      <span className={label} />
      {Array.from({ length: BAR }, (_, k) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a column is its place
        <span key={k} className={`min-w-0 flex-1 text-center ${beat(k)}`}>
          {k % 4 === 0 ? k + 1 : ''}
        </span>
      ))}
    </div>
  );
}

function MelodyStrip({ tracker, index, step, root, onChange, onEdit, onPage }: StripProps) {
  const track = tracker.tracks[index] ?? tracker.tracks[0];
  // Cells count from the page's start; their names from the pattern's.
  const first = track.first;
  const shown = shownSteps(first, track.length);
  const setTrack = (change: Partial<Track>) => onChange(withTrack(tracker, index, change));
  const stepAt = (i: number): Step =>
    track.steps[i] ?? { on: false, pitch: 0, hold: 0, velocity: VELOCITY_MAX, nudge: 0 };
  const setStep = (i: number, change: Partial<Step>) => {
    const steps = Array.from({ length: STEPS }, (_, j) => stepAt(j));
    steps[i] = { ...steps[i], ...change };
    setTrack({ steps });
  };
  const bars = Array.from({ length: Math.ceil(shown / BAR) }, (_, b) => b);

  // Entering music from the keyboard, tracker-style. The octave the piano
  // keys sound in, a bar copied to paste, and the grid to move focus in.
  const [keyOctave, setKeyOctave] = useState(4);
  const clip = useRef<Step[] | null>(null);
  const grid = useRef<HTMLDivElement>(null);
  const focusStep = (row: string, i: number) =>
    grid.current?.querySelector<HTMLElement>(`[data-row="${row}"][data-step="${i}"]`)?.focus();

  // The step last focused, which the Pattern menu's commands act on.
  const cursor = useRef(0);

  /** One of the Pattern commands, on bar `on` of the page. The menu and the keys share it. */
  const pattern = (cmd: string, on: number) => {
    // Edits count bars from the pattern's start.
    const bar = first / BAR + on;
    switch (cmd) {
      case 'copy':
        clip.current = Array.from({ length: BAR }, (_, k) => stepAt(on * BAR + k));
        break;
      case 'paste':
        if (clip.current) onEdit({ op: 'paste_bar', bar, steps: clip.current });
        break;
      case 'repeat':
        onEdit({ op: 'repeat_bar', from: bar });
        break;
      case 'duplicate':
        onEdit({ op: 'duplicate' });
        break;
      case 'clear':
        onEdit({ op: 'clear_bar', bar });
        break;
      case 'up':
        onEdit({ op: 'transpose', semis: 1, bar });
        break;
      case 'down':
        onEdit({ op: 'transpose', semis: -1, bar });
        break;
      case 'octave-up':
        onEdit({ op: 'transpose', semis: 12, bar });
        break;
      case 'octave-down':
        onEdit({ op: 'transpose', semis: -12, bar });
        break;
      case 'rotate-back':
        onEdit({ op: 'rotate', by: -1 });
        break;
      case 'rotate-forward':
        onEdit({ op: 'rotate', by: 1 });
        break;
      default:
        break;
    }
  };
  // The Pattern menu's items arrive as app-kit's `command` event, carrying
  // their id. Read through a ref, so the listener is registered once and
  // still sees the track as it is now.
  const patternRef = useRef(pattern);
  patternRef.current = pattern;
  const lastRef = useRef(0);
  lastRef.current = Math.max(0, shown - 1);
  useEffect(() => {
    const unlisten = listen<string>('command', (e) => {
      if (e.payload.startsWith('pattern-')) {
        const on = Math.min(cursor.current, lastRef.current);
        patternRef.current(e.payload.slice('pattern-'.length), Math.floor(on / BAR));
      }
    });
    return () => {
      void unlisten.then((off) => off());
    };
  }, []);

  const onGridKey = (e: KeyboardEvent<HTMLDivElement>) => {
    // A cell that handled the key itself (a pitch drag key, say) is done.
    if (e.defaultPrevented) return;
    const cell = (e.target as HTMLElement).closest<HTMLElement>('[data-step]');
    if (!cell) return;
    const i = Number(cell.dataset.step);
    const row = cell.dataset.row ?? 'steps';
    const bar = Math.floor(i / BAR);
    const handled = () => e.preventDefault();

    if (e.metaKey || e.ctrlKey) {
      // The menu's Pattern commands, by their keys. The menu owns these
      // accelerators on macOS and the keys never get here; this is for when
      // the menu could not be built.
      const keys: Record<string, string> = {
        c: 'copy',
        v: 'paste',
        d: 'duplicate',
        backspace: 'clear',
        arrowup: e.shiftKey ? 'octave-up' : 'up',
        arrowdown: e.shiftKey ? 'octave-down' : 'down',
      };
      const cmd = keys[e.key.toLowerCase()];
      if (!cmd || (cmd === 'paste' && !clip.current)) return;
      pattern(cmd, bar);
      handled();
      return;
    }
    // Alt+arrows are the menu's (Move Earlier, Move Later), not a step's.
    if (e.altKey) return;

    if (e.key === 'ArrowLeft') {
      focusStep(row, Math.max(0, i - 1));
    } else if (e.key === 'ArrowRight') {
      focusStep(row, Math.min(shown - 1, i + 1));
    } else if (turnPage(e.key, track, onPage)) {
      // Turned.
    } else if (e.key === '[' || e.key === ']') {
      onEdit({ op: 'rotate', by: e.key === ']' ? 1 : -1 });
    } else if (e.code === 'KeyZ') {
      setKeyOctave((o) => Math.max(0, o - 1));
    } else if (e.code === 'KeyX') {
      setKeyOctave((o) => Math.min(8, o + 1));
    } else if (e.code in PIANO) {
      // The key names a real note. Pitches are semitones from the sample, so
      // with a root note that is the note minus the root, and without one the
      // note is taken against middle C.
      const midi = 12 * (keyOctave + 1) + PIANO[e.code];
      setStep(i, { on: true, pitch: midi - (root ?? 60) });
      focusStep(row, Math.min(shown - 1, i + 1));
    } else if (row === 'steps' && (e.key === 'Backspace' || e.key === 'Delete')) {
      setStep(i, { on: false, pitch: 0, hold: 0, velocity: VELOCITY_MAX, nudge: 0 });
    } else {
      return;
    }
    handled();
  };

  return (
    <div className="flex flex-col gap-2 text-xs text-muted-foreground">
      {/* Steps over their pitches and holds, a column a sixteenth, like a
          tracker's columns under its triggers. A bar to a row. */}
      {/* biome-ignore lint/a11y/noStaticElementInteractions: keys bubble up from the focusable cells */}
      <div
        ref={grid}
        onKeyDown={onGridKey}
        onFocus={(e) => {
          const at = (e.target as HTMLElement).closest<HTMLElement>('[data-step]');
          if (at) cursor.current = Number(at.dataset.step);
        }}
        className="flex min-w-0 flex-col gap-3"
      >
        {bars.map((bar) => {
          const start = bar * BAR;
          const cells = Array.from({ length: Math.min(BAR, shown - start) }, (_, k) => start + k);
          const at = first / BAR + bar + 1;
          return (
            <div key={bar} className="flex min-w-0 flex-col gap-1">
              <fieldset className="flex min-w-0 items-center gap-1" aria-label={`Steps, bar ${at}`}>
                <span className={MELODY_LABEL}>{track.length > BAR ? `Bar ${at}` : 'Steps'}</span>
                {cells.map((i, k) => {
                  const set = stepAt(i).on;
                  const playing = step === i;
                  return (
                    <button
                      key={i}
                      type="button"
                      data-row="steps"
                      data-step={i}
                      aria-pressed={set}
                      aria-label={`Step ${first + i + 1}`}
                      title={`Step ${first + i + 1}`}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => setStep(i, { on: !set })}
                      className={`h-6 min-w-0 flex-1 rounded-sm border transition-colors ${beat(k)} ${
                        set ? 'border-primary bg-primary' : 'border-border hover:bg-muted'
                      } ${
                        playing ? 'ring-2 ring-foreground ring-offset-1 ring-offset-background' : ''
                      }`}
                    />
                  );
                })}
                <Rest from={cells.length} />
              </fieldset>
              <NumberRow name="Pitch">
                {cells.map((i, k) => (
                  <NumberCell
                    key={i}
                    kind={PITCH}
                    step={i}
                    number={first + i}
                    className={beat(k)}
                    value={stepAt(i).pitch}
                    root={root}
                    set={stepAt(i).on}
                    onChange={(pitch) => setStep(i, { pitch })}
                  />
                ))}
              </NumberRow>
              <NumberRow name="Velocity">
                {cells.map((i, k) => (
                  <NumberCell
                    key={i}
                    kind={VELOCITY}
                    step={i}
                    number={first + i}
                    className={beat(k)}
                    value={stepAt(i).velocity}
                    root={root}
                    set={stepAt(i).on}
                    onChange={(velocity) => setStep(i, { velocity })}
                  />
                ))}
              </NumberRow>
              <NumberRow name="Nudge">
                {cells.map((i, k) => (
                  <NumberCell
                    key={i}
                    kind={NUDGE}
                    step={i}
                    number={first + i}
                    className={beat(k)}
                    value={stepAt(i).nudge}
                    root={root}
                    set={stepAt(i).on}
                    onChange={(nudge) => setStep(i, { nudge })}
                  />
                ))}
              </NumberRow>
              <NumberRow name="Hold">
                {cells.map((i, k) => (
                  <NumberCell
                    key={i}
                    kind={HOLD}
                    step={i}
                    number={first + i}
                    className={beat(k)}
                    value={stepAt(i).hold}
                    root={root}
                    set={stepAt(i).on}
                    onChange={(hold) => setStep(i, { hold })}
                  />
                ))}
              </NumberRow>
            </div>
          );
        })}
      </div>
      <StepNumbers label={MELODY_LABEL} />

      <div className="flex items-center gap-4 font-mono text-[10px] tabular-nums">
        <span title="Keys: A W S E D F T G Y H U J K play C to C in this octave and enter the note on the focused step, then move on. Z and X change octave. Arrows move between steps, Page Up and Page Down between pages. [ and ] rotate the steps. The Pattern menu copies, pastes, repeats, clears and transposes the bar of the step last focused (⌥⌘C, ⌥⌘V, ⌥⌘D, ⌥⌘⌫, ⌃⌘↑ and ⌃⌘↓), doubles the pattern (Double Pattern), and rotates the track (⌘[ and ⌘]). Delete clears a step.">
          keys C{keyOctave}
        </span>
        {hiddenSteps(track) > 0 && (
          <span title="Kept from a longer pattern. Lengthen it to see and change them.">
            +{hiddenSteps(track)} past step {track.length}
          </span>
        )}
      </div>
    </div>
  );
}

/** The width of a melody row's name, left of its cells. */
const MELODY_LABEL = 'w-16 shrink-0 text-[11px]';

/** A row of numbers, named at its left. */
function NumberRow({ name, children }: { name: string; children: ReactNode[] }) {
  return (
    <fieldset className="flex min-w-0 items-center gap-1" aria-label={name}>
      <span className={`${MELODY_LABEL} text-muted-foreground/70`}>{name}</span>
      {children}
      <Rest from={children.length} />
    </fieldset>
  );
}

/** A hit at full velocity, and the ghost note a second click leaves. `HIT_MAX` and `HIT_GHOST` in Rust. */
const HIT_MAX = 127;
const HIT_GHOST = 48;
/** What a click on a drum step does: off, then full, then a ghost note, then off. */
const nextHit = (v: number) => (v === 0 ? HIT_MAX : v === HIT_MAX ? HIT_GHOST : 0);

/**
 * A drums track's grid (Georg, 2026-10-03): a row per lane, in the kit's
 * order and named for it (epic 49), a column a sixteenth, and any number of
 * lanes on one step.
 * It runs on the tracks' clock with the track's own length, so a bar of
 * drums loops under a longer line. Its switch, level, tune and decay are the
 * track's card.
 */
function KitGrid({
  offGrid,
  kit,
  first,
  length,
  name,
  step,
  lanes,
  materials,
  onLanePlays,
  onChange,
}: {
  /** Each lane's hits between the steps, in ticks. */
  offGrid: number[][];
  kit: Kit;
  /** The step the page starts at, and the pattern's length, in steps. */
  first: number;
  length: number;
  /** The track's name, for the cells' labels. */
  name: string;
  /** The page's step playing, from zero, or -1. */
  step: number;
  lanes: LaneUi;
  materials: MaterialView[];
  onLanePlays: (lane: number, kind: string, material: number | null) => void;
  onChange: (next: Kit) => void;
}) {
  const shown = shownSteps(first, length);
  const bars = Array.from({ length: Math.ceil(shown / BAR) }, (_, b) => b);
  const setHit = (lane: number, i: number, v: number) => {
    const hits = Array.from({ length: STEPS }, (_, j) => kit.lanes[lane]?.hits[j] ?? 0);
    hits[i] = v;
    onChange({ ...kit, lanes: kit.lanes.map((l, n) => (n === lane ? { ...l, hits } : l)) });
  };
  return (
    <div className="flex flex-col gap-3">
      {bars.map((bar) => {
        const start = bar * BAR;
        const cells = Array.from({ length: Math.min(BAR, shown - start) }, (_, k) => start + k);
        const at = first / BAR + bar + 1;
        return (
          <div key={bar} className="flex min-w-0 flex-col">
            {length > BAR && <span className="text-[11px]">Bar {at}</span>}
            {kit.lanes.map((lane, n) => (
              <fieldset
                // biome-ignore lint/suspicious/noArrayIndexKey: the webview has no lane id, only its place
                key={n}
                className={`flex h-7 min-w-0 items-center gap-1 rounded-sm ${
                  lanes.selected === n ? 'bg-muted/60' : ''
                }`}
                aria-label={`${name}, ${lane.label}, bar ${at}`}
              >
                <span className="flex w-24 shrink-0 items-center overflow-hidden">
                  <LaneName
                    label={lane.label}
                    selected={lanes.selected === n}
                    renaming={bar === 0 && lanes.selected === n && lanes.renaming}
                    onSelect={() => lanes.onSelect(n)}
                    onRenameStart={() => lanes.onRenameStart(n)}
                    onRename={(name) => lanes.onRename(n, name)}
                    onRemove={() => lanes.onRemove(n)}
                  />
                </span>
                <span className="flex w-28 shrink-0 items-center overflow-hidden pr-1">
                  {bar === 0 && (
                    <LanePlays
                      lane={lane}
                      materials={materials}
                      onPick={(kind, material) => onLanePlays(n, kind, material)}
                    />
                  )}
                </span>
                {cells.map((i, k) => {
                  const v = lane.hits[i] ?? 0;
                  const playing = step === i;
                  const label = `${lane.label}, step ${first + i + 1}`;
                  const from = (first + i) * STEP_TICKS;
                  const off = (offGrid[n] ?? []).filter((t) => t >= from && t < from + STEP_TICKS);
                  return (
                    <button
                      key={i}
                      type="button"
                      aria-pressed={v > 0}
                      aria-label={label}
                      title={
                        v === 0
                          ? `${label}. Click for a hit, again for a ghost note.`
                          : `${label}: velocity ${v}. Click to ${v === HIT_MAX ? 'make it a ghost note' : 'clear it'}.`
                      }
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => setHit(n, i, nextHit(v))}
                      className={`relative h-5 min-w-0 flex-1 rounded-sm border transition-colors ${beat(k)} ${
                        v === 0
                          ? 'border-border hover:bg-muted'
                          : v >= HIT_MAX
                            ? 'border-primary bg-primary'
                            : 'border-primary bg-primary/40'
                      } ${playing ? 'ring-2 ring-foreground ring-offset-1 ring-offset-background' : ''}`}
                    >
                      {off.map((t) => (
                        <span
                          key={t}
                          data-off-grid={t}
                          title="A hit between steps. It plays where it is, and the grid doesn't move it."
                          className="absolute inset-y-0 w-0.5 rounded-sm bg-foreground"
                          style={{ left: `${((t - from) / STEP_TICKS) * 100}%` }}
                        />
                      ))}
                    </button>
                  );
                })}
                <Rest from={cells.length} />
              </fieldset>
            ))}
          </div>
        );
      })}
      <StepNumbers label="w-[13.25rem] shrink-0" />
    </div>
  );
}

/**
 * A lane's name beside its row: click to select the lane, double-click to
 * rename it in place. Enter or leaving the field commits, Escape cancels.
 */
function LaneName({
  label,
  selected,
  renaming,
  onSelect,
  onRenameStart,
  onRename,
  onRemove,
}: {
  label: string;
  selected: boolean;
  renaming: boolean;
  onSelect: () => void;
  onRenameStart: () => void;
  onRename: (name: string | null) => void;
  onRemove: () => void;
}) {
  const cancelled = useRef(false);
  if (renaming) {
    return (
      <input
        // biome-ignore lint/a11y/noAutofocus: the field exists because the person asked to rename
        autoFocus
        defaultValue={label}
        aria-label="Lane name"
        onFocus={(e) => {
          cancelled.current = false;
          e.currentTarget.select();
        }}
        onBlur={(e) => onRename(cancelled.current ? null : e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') e.currentTarget.blur();
          if (e.key === 'Escape') {
            cancelled.current = true;
            e.currentTarget.blur();
          }
        }}
        className="w-24 rounded-sm border border-border bg-transparent px-1 text-xs text-foreground"
      />
    );
  }
  return (
    <button
      type="button"
      aria-pressed={selected}
      title="Click to select the lane. Double-click to rename it, Backspace to remove it."
      onClick={onSelect}
      onDoubleClick={onRenameStart}
      onKeyDown={(e) => {
        if (e.key !== 'Backspace' && e.key !== 'Delete') return;
        // Ours, not the selected effect's: the window's handler would take
        // it out of its chain.
        e.preventDefault();
        e.stopPropagation();
        onRemove();
      }}
      className={`truncate rounded-sm px-1 text-xs ${
        selected ? 'bg-primary/15 text-primary' : 'hover:text-foreground'
      }`}
    >
      {label}
    </button>
  );
}

/**
 * The computer keyboard as a piano, in the tracker's layout: the home row is
 * the white keys and the row above the black ones. Semitones above C.
 */
const PIANO: Record<string, number> = {
  KeyA: 0,
  KeyW: 1,
  KeyS: 2,
  KeyE: 3,
  KeyD: 4,
  KeyF: 5,
  KeyT: 6,
  KeyG: 7,
  KeyY: 8,
  KeyH: 9,
  KeyU: 10,
  KeyJ: 11,
  KeyK: 12,
  KeyO: 13,
  KeyL: 14,
};

/** What a row of numbers under the steps is, so one cell can draw any of them. */
interface CellKind {
  /** `data-row`, and the name of the row's fieldset. */
  row: 'pitch' | 'hold' | 'velocity' | 'nudge';
  label: string;
  min: number;
  max: number;
  /** The value that means "not set": drawn dim. */
  rest: number;
  /** How far a drag moves before the value moves by one, in pixels. */
  pxPerUnit: number;
  /** What Shift and the arrows move it by. */
  bigStep: number;
  /** What the cell shows, given the value and the material's root. */
  show: (value: number, root: number | null) => string;
  /** The tooltip. */
  title: (step: number, value: number, root: number | null) => string;
}

/** Semitones a step can be pitched, either way. `PITCH_RANGE` in Rust. */
const PITCH_RANGE = 24;
/** The longest a step can be held, in sixteenths. `HOLD_MAX` in Rust. */
const HOLD_MAX = 16;
/** The most a step can be nudged, in ms. `NUDGE_MAX_MS` in Rust. */
const NUDGE_MAX = 50;
/** A step at full velocity. `VELOCITY_MAX` in Rust. */
const VELOCITY_MAX = 127;

const PITCH: CellKind = {
  row: 'pitch',
  label: 'pitch',
  min: -PITCH_RANGE,
  max: PITCH_RANGE,
  rest: 0,
  pxPerUnit: 6,
  bigStep: 12,
  show: (v, root) => (root !== null ? noteName(root + v) : v > 0 ? `+${v}` : String(v)),
  title: (step, v, root) =>
    `Step ${step + 1}: ${root === null ? '' : `${noteName(root + v)}, `}${v > 0 ? '+' : ''}${v} semitones from the sample. Drag or use the arrows, Shift for an octave. Double-click to clear.`,
};

const HOLD: CellKind = {
  row: 'hold',
  label: 'hold',
  min: 0,
  max: HOLD_MAX,
  rest: 0,
  pxPerUnit: 8,
  bigStep: 4,
  show: (v) => (v === 0 ? '·' : String(v)),
  title: (step, v) =>
    v === 0
      ? `Step ${step + 1}: held for the patch's own Hold time. Drag or use the arrows to hold it for a number of sixteenths. Heard when the patch's Length is Hold.`
      : `Step ${step + 1}: held for ${v} sixteenth${v === 1 ? '' : 's'}. Double-click to go back to the patch's Hold.`,
};

const VELOCITY: CellKind = {
  row: 'velocity',
  label: 'velocity',
  min: 0,
  max: VELOCITY_MAX,
  rest: VELOCITY_MAX,
  pxPerUnit: 2,
  bigStep: 16,
  show: (v) => (v === VELOCITY_MAX ? '·' : String(v)),
  title: (step, v) =>
    v === VELOCITY_MAX
      ? `Step ${step + 1}: full velocity. Drag or use the arrows to play it softer.`
      : `Step ${step + 1}: velocity ${v} of ${VELOCITY_MAX}. Double-click to go back to full.`,
};

const NUDGE: CellKind = {
  row: 'nudge',
  label: 'nudge',
  min: -NUDGE_MAX,
  max: NUDGE_MAX,
  rest: 0,
  pxPerUnit: 3,
  bigStep: 10,
  show: (v) => (v === 0 ? '·' : v > 0 ? `+${v}` : String(v)),
  title: (step, v) =>
    v === 0
      ? `Step ${step + 1}: on the grid. Drag or use the arrows to play it early (down) or late (up), in milliseconds.`
      : `Step ${step + 1}: ${Math.abs(v)} ms ${v < 0 ? 'early' : 'late'}. Double-click to put it back on the grid. Held to a fifth of a step.`,
};

/**
 * One step's number in a row under the triggers: its pitch, hold or velocity.
 *
 * Drag up or down, or focus it and use the arrows, Shift for a bigger move.
 * Double-click, Backspace or 0 puts it back at rest. A focusable element
 * rather than a button or a number field, so Space still starts and stops
 * playback while a cell has focus.
 */
function NumberCell({
  kind,
  step,
  number,
  className,
  value,
  root,
  set,
  onChange,
}: {
  kind: CellKind;
  /** The cell's place on the page. */
  step: number;
  /** Its step of the pattern, from zero. */
  number: number;
  className: string;
  value: number;
  root: number | null;
  /** Whether the step above it is on; an off step's number is drawn quieter. */
  set: boolean;
  onChange: (value: number) => void;
}) {
  const drag = useRef<{ y: number; from: number } | null>(null);
  const commit = (next: number) => {
    const clamped = Math.max(kind.min, Math.min(kind.max, Math.round(next)));
    if (clamped !== value) onChange(clamped);
  };
  const tone =
    value === kind.rest
      ? 'text-muted-foreground/40'
      : set
        ? 'text-foreground'
        : 'text-muted-foreground';

  return (
    <div
      role="spinbutton"
      tabIndex={0}
      data-row={kind.row}
      data-step={step}
      aria-label={`Step ${number + 1} ${kind.label}`}
      aria-valuemin={kind.min}
      aria-valuemax={kind.max}
      aria-valuenow={value}
      title={kind.title(number, value, root)}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { y: e.clientY, from: value };
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (d) commit(d.from + (d.y - e.clientY) / kind.pxPerUnit);
      }}
      onPointerUp={() => {
        drag.current = null;
      }}
      onPointerCancel={() => {
        drag.current = null;
      }}
      onDoubleClick={() => commit(kind.rest)}
      onKeyDown={(e) => {
        // ⌘, Ctrl and Alt are the strip's bar and effect shortcuts.
        if (e.metaKey || e.ctrlKey || e.altKey) return;
        const by = e.shiftKey ? kind.bigStep : 1;
        if (e.key === 'ArrowUp') commit(value + by);
        else if (e.key === 'ArrowDown') commit(value - by);
        else if (e.key === 'Backspace' || e.key === 'Delete' || e.key === '0') commit(kind.rest);
        else return;
        e.preventDefault();
      }}
      className={`flex h-5 min-w-0 flex-1 cursor-ns-resize select-none items-center justify-center rounded-sm font-mono text-[10px] tabular-nums outline-none hover:bg-muted focus-visible:ring-1 focus-visible:ring-ring ${className} ${tone}`}
    >
      {kind.show(value, root)}
    </div>
  );
}

/** Steps that are on past the track's end. */
function hiddenSteps(track: Track): number {
  return track.steps.slice(Math.max(0, track.length - track.first)).filter((s) => s.on).length;
}

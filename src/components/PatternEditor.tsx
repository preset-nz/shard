import { Icons } from '@preset.nz/ux-kit';
import { type ReactNode, useState } from 'react';
import type { ClipEdit, PatchInfo, TimelineClip, TimelineTrack, Track } from '@/audio';
import { CommitField } from '@/components/CommitField';
import { PaneHeader } from '@/components/PaneHeader';
import { PlaysPicker } from '@/components/PlaysPicker';
import { lengthLabel, parseLength } from '@/components/patternLength';
import { clipsUsing } from '@/components/timeline/clipCommands';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';

export type MelodyView = 'steps' | 'roll';

/** Steps shown at a time. `STEPS` in Rust. */
const PAGE = 64;

/** A pattern by its letter is "Pattern A"; one given a name goes by it. */
const patternName = (label: string) => (/^[A-Z]{1,2}$/.test(label) ? `Pattern ${label}` : label);

const TEXT_BUTTON =
  'rounded-sm px-1.5 py-0.5 hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40';

/**
 * The selected clip's editor, under the song (epic 64): which track it is,
 * then the pattern's picker, name, length, how many clips play it and Make
 * Unique, then the steps.
 */
export function PatternEditor({
  name,
  drums,
  track,
  timeline,
  clip,
  patches,
  onPlays,
  onEdit,
  onLength,
  onPage,
  view = 'steps',
  onView,
  collapsed,
  onCollapsed,
  children,
}: {
  /** The track's name. */
  name: string;
  drums: boolean;
  /** The track as the tracker has it: the pattern's length and the page. */
  track: Track;
  /** The same track's patterns and clips. */
  timeline: TimelineTrack;
  clip: TimelineClip;
  patches: PatchInfo[];
  onPlays: (id: number) => void;
  onEdit: (edit: ClipEdit) => void;
  onLength: (steps: number) => void;
  onPage: (first: number) => void;
  /** A melody pattern's two views. A kit has only its grid. */
  view?: MelodyView;
  onView?: (view: MelodyView) => void;
  collapsed: boolean;
  onCollapsed: (collapsed: boolean) => void;
  /** The steps, or the roll. */
  children: ReactNode;
}) {
  const pattern = timeline.patterns.find((p) => p.id === clip.pattern);
  const using = clipsUsing(timeline, clip.pattern).length;
  const [renaming, setRenaming] = useState<number | null>(null);
  const label = pattern?.label ?? '';
  const last = Math.min(track.length, track.first + PAGE);
  // The roll takes what height there is; the steps take what they need.
  const roll = !drums && view === 'roll';

  return (
    <section
      aria-label="Pattern editor"
      className={`flex min-h-0 flex-col ${roll && !collapsed ? 'flex-1' : ''}`}
    >
      <PaneHeader
        title={name}
        detail={drums ? 'Kit' : undefined}
        what="the editor"
        collapsed={collapsed}
        onCollapsed={onCollapsed}
      />
      {!collapsed && (
        <>
          <div className="flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1 py-2.5 text-xs text-muted-foreground">
            {pattern && renaming === pattern.id ? (
              <CommitField
                autoFocus
                value={label}
                label="Pattern name"
                className="w-32 border-border"
                onCommit={(next) => {
                  if (next) onEdit({ op: 'rename', pattern: pattern.id, label: next });
                }}
                onDone={() => setRenaming(null)}
              />
            ) : (
              <DropdownMenu modal={false}>
                <DropdownMenuTrigger
                  render={
                    <button
                      type="button"
                      aria-label="Pattern"
                      title="The pattern this clip plays"
                      onMouseDown={(e) => e.preventDefault()}
                      className="-ml-1.5 flex items-center gap-1 rounded-sm px-1.5 py-0.5 text-foreground hover:bg-muted"
                    />
                  }
                >
                  {pattern ? patternName(label) : 'No pattern'}
                  <Icons.CaretDownIcon size={10} />
                </DropdownMenuTrigger>
                {/* Focus stays put, or closing would take it from the name field. */}
                <DropdownMenuContent className="w-44" finalFocus={false}>
                  <DropdownMenuRadioGroup
                    value={clip.pattern}
                    onValueChange={(id: number) => {
                      if (id !== clip.pattern) {
                        onEdit({ op: 'change_pattern', clip: clip.id, pattern: id });
                      }
                    }}
                  >
                    {timeline.patterns.map((p) => (
                      <DropdownMenuRadioItem
                        key={p.id}
                        value={p.id}
                        closeOnClick
                        className="text-xs"
                      >
                        {patternName(p.label)}
                      </DropdownMenuRadioItem>
                    ))}
                  </DropdownMenuRadioGroup>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    className="text-xs"
                    onClick={() => onEdit({ op: 'change_pattern', clip: clip.id })}
                  >
                    New Pattern
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    className="text-xs"
                    disabled={!pattern}
                    onClick={() => setRenaming(clip.pattern)}
                  >
                    Rename Pattern
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            )}
            <span aria-hidden>·</span>
            <CommitField
              value={lengthLabel(track.length)}
              label="Length"
              title="The pattern's length: bars from 1 to 256, or 4 steps or 8 steps"
              className="border-transparent font-[inherit] hover:border-border"
              onCommit={(text) => {
                const steps = parseLength(text);
                if (steps !== null && steps !== track.length) onLength(steps);
              }}
            />
            {using > 1 && (
              <>
                <span aria-hidden>·</span>
                <span
                  className="px-1"
                  title="Clips playing this pattern, lit in the song. An edit changes them all."
                >
                  {using} clips
                </span>
              </>
            )}
            {!roll && track.length > PAGE && (
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  aria-label="Earlier bars"
                  title="Earlier bars (Page Up)"
                  disabled={track.first === 0}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => onPage(track.first - PAGE)}
                  className={TEXT_BUTTON}
                >
                  <Icons.CaretLeftIcon size={11} />
                </button>
                <span className="font-mono text-[11px] tabular-nums">
                  Bars {track.first / 16 + 1}–{Math.ceil(last / 16)}
                </span>
                <button
                  type="button"
                  aria-label="Later bars"
                  title="Later bars (Page Down)"
                  disabled={last >= track.length}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => onPage(track.first + PAGE)}
                  className={TEXT_BUTTON}
                >
                  <Icons.CaretRightIcon size={11} />
                </button>
              </div>
            )}
            <div className="ml-auto flex items-center gap-3">
              {!drums && <PlaysPicker patches={patches} value={track.patch} onPick={onPlays} />}
              <button
                type="button"
                title="Give this clip its own copy of the pattern"
                disabled={using < 2}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => onEdit({ op: 'make_unique', clip: clip.id })}
                className={TEXT_BUTTON}
              >
                Make Unique
              </button>
              {!drums && (
                <fieldset aria-label="Pattern view" className="flex">
                  {(['steps', 'roll'] as const).map((v) => (
                    <button
                      key={v}
                      type="button"
                      aria-pressed={view === v}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => onView?.(v)}
                      className={`${TEXT_BUTTON} ${view === v ? 'bg-muted text-foreground' : ''}`}
                    >
                      {v === 'steps' ? 'Steps' : 'Roll'}
                    </button>
                  ))}
                </fieldset>
              )}
            </div>
          </div>
          <div
            className={roll ? 'flex min-h-40 flex-1 flex-col pb-1' : 'min-h-0 overflow-y-auto pb-1'}
          >
            {children}
          </div>
        </>
      )}
    </section>
  );
}

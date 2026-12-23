import { memo } from 'react';
import type { TimelineTrack } from '@/audio';
import { MixSwitch } from '@/components/MixSwitch';
import {
  ContextMenu,
  ContextMenuCheckboxItem,
  ContextMenuContent,
  ContextMenuTrigger,
} from '@/components/ui/context-menu';
import { PatternClip } from './PatternClip';
import type { RepeatStyle, Viewport } from './timelineMath';

/** The header column's width, shared with the ruler. */
export const HEADER_W = 166;

export interface LaneActions {
  onSelectClip: (id: number) => void;
  onSelectTrack: (track: number) => void;
  onMute: (track: number) => void;
  onSolo: (track: number) => void;
  /** Label or Preview, for its clips. */
  onPreview: (track: number, on: boolean) => void;
}

/**
 * One track: its name, mute and solo at the left, its clips in time. Every
 * prop is a plain value or keeps its identity, so a lane renders only when
 * what it shows changes.
 */
export const TimelineLane = memo(function TimelineLane({
  index,
  name,
  track,
  view,
  width,
  repeats,
  selected,
  selectedClip,
  linkedPattern,
  mute,
  solo,
  heardMute,
  heardSolo,
  heard,
  actions,
}: {
  index: number;
  name: string;
  track: TimelineTrack;
  view: Viewport;
  width: number;
  repeats: RepeatStyle;
  /** Whether this is the selected track. */
  selected: boolean;
  /** The selected clip, when it is on this lane. */
  selectedClip: number | null;
  /** The pattern the selected clip plays, when it is on this lane. */
  linkedPattern: number | null;
  mute: boolean;
  solo: boolean;
  heardMute: boolean;
  heardSolo: boolean;
  /** Whether it sounds under the mutes and solos: its clips dim when not. */
  heard: boolean;
  actions: LaneActions;
}) {
  // An unpressed switch shows on the row under the pointer and the selected one.
  const quiet = (on: boolean) =>
    on || selected ? 'flex' : 'flex opacity-0 group-hover:opacity-100 focus-within:opacity-100';
  return (
    <div
      data-lane={index}
      data-selected={selected || undefined}
      className="group flex h-6 shrink-0 border-b border-foreground/6"
    >
      <div
        className={`flex shrink-0 items-center gap-1 pr-2 pl-3 text-xs ${
          selected ? 'text-foreground' : 'text-muted-foreground'
        }`}
        style={{ width: HEADER_W }}
      >
        <ContextMenu>
          <ContextMenuTrigger
            render={
              <button
                type="button"
                className="min-w-0 flex-1 truncate text-left"
                title={name}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => actions.onSelectTrack(index)}
              />
            }
          >
            {name}
          </ContextMenuTrigger>
          <ContextMenuContent className="w-48" finalFocus={false}>
            <ContextMenuCheckboxItem
              checked={track.preview}
              onCheckedChange={(on) => actions.onPreview(index, on)}
              closeOnClick
            >
              Show Clip Contents
            </ContextMenuCheckboxItem>
          </ContextMenuContent>
        </ContextMenu>
        <span className={quiet(mute || heardMute)}>
          <MixSwitch
            letter="M"
            verb="Mute"
            name={name}
            on={mute}
            heard={heardMute}
            chord="⌃M"
            onToggle={() => actions.onMute(index)}
          />
        </span>
        <span className={quiet(solo || heardSolo)}>
          <MixSwitch
            letter="S"
            verb="Solo"
            name={name}
            on={solo}
            heard={heardSolo}
            chord="⌃S"
            onToggle={() => actions.onSolo(index)}
          />
        </span>
      </div>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: a click on empty lane picks the track, as its name does */}
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: the name beside it is the keyboard's way */}
      <div
        className={`relative min-w-0 flex-1 overflow-hidden ${heard ? '' : 'opacity-55'}`}
        onClick={() => actions.onSelectTrack(index)}
      >
        {track.clips.length === 0 && (
          <span className="absolute top-1 left-1.5 text-[10px] whitespace-nowrap text-muted-foreground/70">
            Drag to draw a clip
          </span>
        )}
        {width > 0 &&
          track.clips.map((c) => {
            const pattern = track.patterns.find((p) => p.id === c.pattern);
            return (
              <PatternClip
                key={c.id}
                clip={c}
                label={pattern?.label ?? ''}
                patternLength={pattern?.length ?? 0}
                view={view}
                width={width}
                repeats={repeats}
                preview={track.preview}
                mark={
                  c.id === selectedClip
                    ? 'selected'
                    : linkedPattern !== null && c.pattern === linkedPattern
                      ? 'linked'
                      : null
                }
                onSelect={actions.onSelectClip}
              />
            );
          })}
      </div>
    </div>
  );
});

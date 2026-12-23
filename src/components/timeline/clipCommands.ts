/**
 * Who Edit's Duplicate and Delete act on, and when the Clip menu is live
 * (epic 64, story 8). The selected clip takes both while the timeline has the
 * focus and no field does; otherwise they stay with what had them.
 */

import type { Timeline, TimelineClip, TimelineTrack } from '@/audio';

export function selectedClip(timeline: Timeline | null): TimelineClip | null {
  for (const t of timeline?.tracks ?? []) {
    const clip = t.clips.find((c) => c.id === timeline?.selected);
    if (clip) return clip;
  }
  return null;
}

/** The ids of the clips on a track that play `pattern`. */
export function clipsUsing(track: TimelineTrack | undefined, pattern: number | null): number[] {
  if (pattern === null) return [];
  return (track?.clips ?? []).filter((c) => c.pattern === pattern).map((c) => c.id);
}

/**
 * The clip the editor shows: the selected one, when it is on the selected
 * track. Null leaves the arrangement's lanes in its place.
 */
export function editorClipOf(timeline: Timeline | null, track: number): TimelineClip | null {
  return timeline?.tracks[track]?.clips.find((c) => c.id === timeline.selected) ?? null;
}

export interface EditSelection {
  /** Whether the Track view, with its timeline, is showing. */
  trackView: boolean;
  /** Whether a text field has the focus. */
  typing: boolean;
  timelineFocused: boolean;
  clip: TimelineClip | null;
  /** Whether the Patch view has a patch selected. */
  patch: boolean;
  /** The note roll's, while it has the focus. */
  roll?: 'note' | 'empty' | null;
  /** Whether Delete has something else: an effect, a patch, a lane, a track. */
  other: boolean;
}

export function editTargets(s: EditSelection) {
  const clip = s.trackView && s.timelineFocused && !s.typing && s.clip !== null;
  const duplicate = clip ? 'clip' : !s.typing && !s.trackView && s.patch ? 'patch' : null;
  // While the roll has the focus, Delete is its note's and nothing else's.
  const remove = clip
    ? 'clip'
    : s.roll
      ? s.roll === 'note'
        ? 'note'
        : null
      : s.other
        ? 'other'
        : null;
  return {
    duplicate: duplicate as 'clip' | 'patch' | null,
    remove: remove as 'clip' | 'note' | 'other' | null,
    /** Add Clip goes to the selected track, at the playhead. */
    addClip: s.trackView,
    /** Make Unique and Loop Clip. */
    onClip: s.trackView && s.clip !== null,
  };
}

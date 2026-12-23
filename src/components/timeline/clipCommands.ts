/**
 * Who Edit's Duplicate and Delete act on, and when the Clip menu is live
 * (epic 64, story 8). The selected clip takes both while the timeline has the
 * focus and no field does; otherwise they stay with what had them.
 */

import type { Timeline, TimelineClip } from '@/audio';

export function selectedClip(timeline: Timeline | null): TimelineClip | null {
  for (const t of timeline?.tracks ?? []) {
    const clip = t.clips.find((c) => c.id === timeline?.selected);
    if (clip) return clip;
  }
  return null;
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
  /** Whether Delete has something else: an effect, a patch, a lane, a track. */
  other: boolean;
}

export function editTargets(s: EditSelection) {
  const clip = s.trackView && s.timelineFocused && !s.typing && s.clip !== null;
  const duplicate = clip ? 'clip' : !s.typing && !s.trackView && s.patch ? 'patch' : null;
  const remove = clip ? 'clip' : s.other ? 'other' : null;
  return {
    duplicate: duplicate as 'clip' | 'patch' | null,
    remove: remove as 'clip' | 'other' | null,
    /** Add Clip goes to the selected track, at the playhead. */
    addClip: s.trackView,
    /** Make Unique and Loop Clip. */
    onClip: s.trackView && s.clip !== null,
  };
}

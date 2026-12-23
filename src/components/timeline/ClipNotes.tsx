import { useEffect, useRef, useState } from 'react';
import { patternNotes, type TimelineTrack } from '@/audio';
import { notesPath } from './notesPath';

/** What a clip's `use` points at. */
export const notesId = (pattern: number) => `clip-notes-${pattern}`;

interface Drawn {
  drums: boolean;
  d: string;
}

/**
 * The paths the clips of the tracks on Preview show: one a pattern, hidden,
 * and read from Rust only when the pattern's revision changes. The clips point
 * at them, so notes arriving render no lane, and an edit to a pattern redraws
 * every clip playing it.
 */
export function ClipNotes({ tracks }: { tracks: TimelineTrack[] }) {
  const [drawn, setDrawn] = useState<ReadonlyMap<number, Drawn>>(new Map());
  // The revision last asked for, by pattern.
  const asked = useRef(new Map<number, number>());
  const wanted = tracks.flatMap((t) => (t.preview ? t.patterns : []));

  useEffect(() => {
    for (const t of tracks) {
      if (!t.preview) continue;
      for (const { id, rev } of t.patterns) {
        if (asked.current.get(id) === rev) continue;
        asked.current.set(id, rev);
        patternNotes(id).then(
          (notes) => {
            // A later revision's answer is the one to keep.
            if (asked.current.get(id) !== rev) return;
            setDrawn((old) => new Map(old).set(id, { drums: notes.drums, d: notesPath(notes) }));
          },
          // Gone before it was read: ask again if it comes back.
          () => asked.current.delete(id),
        );
      }
    }
  }, [tracks]);

  if (wanted.length === 0) return null;
  return (
    <svg aria-hidden width={0} height={0} className="pointer-events-none absolute">
      <defs>
        {wanted.map(({ id }) => {
          const p = drawn.get(id);
          return p ? (
            <path
              key={id}
              id={notesId(id)}
              d={p.d}
              fill="none"
              stroke="currentColor"
              strokeWidth={p.drums ? 1.5 : 2}
              vectorEffect="non-scaling-stroke"
            />
          ) : null;
        })}
      </defs>
    </svg>
  );
}

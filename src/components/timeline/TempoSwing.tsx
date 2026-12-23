import { Slider } from '@/components/ui/slider';

const TEMPO_MIN = 40;
const TEMPO_MAX = 240;
/**
 * Swing is stored as the delay of every second sixteenth, 0 to 0.5 of one,
 * and shown the drum-machine way, 50 % straight to 75 % heavy, so the 56 % in
 * `design/drum-programming.md` means what it says.
 */
const toPercent = (swing: number) => 50 + swing * 50;
const fromPercent = (percent: number) => (percent - 50) / 50;

const first = (v: number | readonly number[]) => (Array.isArray(v) ? v[0] : (v as number));

/** The arrangement's tempo and swing, in the song's header: they belong to no one track. */
export function TempoSwing({
  tempo,
  swing,
  onChange,
}: {
  tempo: number;
  swing: number;
  onChange: (change: { tempo?: number; swing?: number }) => void;
}) {
  return (
    // A press here is not one on the timeline, which would give it Delete.
    <div
      className="mr-3 flex items-center gap-4 text-[11px] text-muted-foreground"
      onPointerDown={(e) => e.stopPropagation()}
    >
      <div className="flex items-center gap-2">
        Tempo
        <Slider
          value={[tempo]}
          min={TEMPO_MIN}
          max={TEMPO_MAX}
          step={1}
          className="w-24"
          aria-label="Tempo"
          onValueChange={(v) => onChange({ tempo: Math.round(first(v)) })}
        />
        <span className="w-14 font-mono tabular-nums">{Math.round(tempo)} BPM</span>
      </div>
      <div className="flex items-center gap-2">
        Swing
        <Slider
          value={[toPercent(swing)]}
          min={50}
          max={75}
          step={1}
          className="w-20"
          aria-label="Swing"
          onValueChange={(v) => onChange({ swing: fromPercent(first(v)) })}
        />
        <span className="w-8 font-mono tabular-nums">{Math.round(toPercent(swing))}%</span>
      </div>
    </div>
  );
}

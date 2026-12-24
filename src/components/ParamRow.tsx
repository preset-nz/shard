import type { FieldRendererProps } from '@preset.nz/facets';
import { Fragment } from 'react';
import {
  denormalise,
  format,
  isArrangement,
  isTrack,
  type KnobInfo,
  type MappingsView,
  type MaterialsView,
  type ModulationView,
  type Modulator,
  modulatorsOf,
  type NewModulator,
  normalise,
  type ParamInfo,
} from '@/audio';
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuGroup,
  ContextMenuItem,
  ContextMenuLabel,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
  ContextMenuTrigger,
} from '@/components/ui/context-menu';
import { Slider } from '@/components/ui/slider';

/** A one-thumb slider's value: Base UI hands over a number or an array. */
const first = (v: number | readonly number[]) => (Array.isArray(v) ? v[0] : (v as number));

/**
 * Knobs under a heading of "device · channel", which is the namespace these
 * boxes actually have: the LPD8's programs and the Launch Control's templates
 * are channels, and forty controls in one flat list say nothing about which
 * face of which box they are on. Order follows the list, so controls stay put
 * as they are learned.
 */
function groupKnobs(knobs: KnobInfo[]): [string, KnobInfo[]][] {
  const by = new Map<string, KnobInfo[]>();
  for (const k of knobs) {
    const where = `${k.device} · ${k.bank}`;
    const got = by.get(where);
    if (got) got.push(k);
    else by.set(where, [k]);
  }
  return [...by.entries()];
}

/**
 * One parameter: label, value and slider, and its link to an LFO or envelope.
 *
 * Registered with facets as the custom kind `param`, so the panel still
 * knows nothing about grains. The extra props it reads arrive on the field
 * definition built in scope.ts; the patch's links and what the engine heard
 * arrive on the panel's context, which changes every poll without rebuilding
 * the schema.
 *
 * Right-click links or unlinks: to the patch's own modulators, a global LFO
 * (roadmap row 43), or a new one of either. A linked row shows the modulator it follows, the two
 * ends of its sweep on a second slider, and a mark on the main slider where
 * the engine has moved the value to. The main slider stays the hand's, and is
 * what the value returns to when unlinked.
 *
 * Right-click also picks a MIDI knob, from the ones Settings knows, or learns
 * one by touch (Georg, 2026-09-14: picking is the main path). A mapped row
 * names its control, and while the knob is armed, waiting to pass through
 * the value, a hollow mark shows where the knob physically is so you can see
 * which way to turn.
 */
export interface ParamFieldExtras {
  def: ParamInfo;
}

/** What every row reads from the panel's context. */
export interface ParamRowContext {
  defs: ParamInfo[];
  mod: ModulationView;
  /** Each parameter as the engine last heard it, by id. */
  heard: Record<string, number>;
  /** The active controller map. */
  midi: MappingsView;
  /** The materials, and which generator reads which, for the `material` field. */
  pool: MaterialsView;
  onWire: (node: string, material: number | null) => void;
  onLink: (id: string, source: number, lo: number, hi: number) => void;
  onUnlink: (id: string) => void;
  onLinkNew: (id: string, kind: NewModulator, lo: number, hi: number) => void;
  onLearn: (id: string) => void;
  onMapMidi: (id: string, control: number) => void;
  onForgetMidi: (id: string) => void;
}

/** The link menu's New items, in order. */
const NEW_ITEMS: { kind: NewModulator; label: string }[] = [
  { kind: 'lfo', label: 'New LFO' },
  { kind: 'envelope', label: 'New envelope' },
  { kind: 'global-lfo', label: 'New global LFO' },
];

/** A new link sweeps this far either side of where the hand is. */
const NEW_HALF_WIDTH = 0.125;

/** A sweep around `t`, kept inside the range. */
function around(t: number): [number, number] {
  const lo = Math.max(0, t - NEW_HALF_WIDTH);
  const hi = Math.min(1, t + NEW_HALF_WIDTH);
  return [lo, hi];
}

export function ParamRow({ field, value, onChange, ctx }: FieldRendererProps) {
  const f = field as unknown as ParamFieldExtras & { label?: string; id: string };
  const { def } = f;
  const c = ctx as ParamRowContext;
  const t = typeof value === 'number' ? value : 0;
  const real = denormalise(def, t);

  const link = c.mod.links[def.id];
  const modulators = modulatorsOf(c.mod);
  const source = link ? modulators.find((m) => m.id === link.source) : undefined;
  const heard = c.heard[def.id];
  const mark = source && heard !== undefined ? normalise(def, heard) : null;
  const mapped = c.midi.mappings[def.id];
  const learning = c.midi.learning === def.id;
  // The arrangement's rows follow no modulator yet (Georg, 2026-09-26: later),
  // though a knob maps to them like any other row.
  const arrangement = isArrangement(def.id);
  // A track's effects take links from the global LFOs in epic 65's story f;
  // until the commands know a track, the row offers no link at all.
  const linkable = !isTrack(def.id);
  const own = modulators.filter((m) => !m.global);
  const globals = modulators.filter((m) => m.global);
  const linkItem = (m: Modulator) => (
    <ContextMenuItem
      key={m.id}
      onClick={() =>
        source ? c.onLink(def.id, m.id, link.lo, link.hi) : c.onLink(def.id, m.id, ...around(t))
      }
    >
      {m.kind === 'lfo' ? '∿' : '⌒'} {m.name}
      {link?.source === m.id ? ' ✓' : ''}
    </ContextMenuItem>
  );

  return (
    <ContextMenu>
      <ContextMenuTrigger render={<div className="space-y-1" title={def.description} />}>
        <div className="flex items-baseline gap-2">
          <span className="flex-1 truncate text-xs">{f.label ?? def.name}</span>
          {learning && (
            <span className="shrink-0 animate-pulse text-[10px] text-primary">touch a control</span>
          )}
          {mapped && !learning && (
            <span
              className={`max-w-16 shrink truncate text-[10px] ${
                mapped.armed ? 'text-muted-foreground' : 'text-primary'
              }`}
              title={
                mapped.armed
                  ? `${mapped.control_name} is waiting: turn it past the value.`
                  : `${mapped.control_name} sets this. Right-click to forget.`
              }
            >
              ⦿ {mapped.control_name}
            </span>
          )}
          {link && (
            <span
              className={`max-w-24 shrink truncate text-[10px] ${
                source ? 'text-primary' : 'text-destructive'
              }`}
              title={
                source
                  ? `Follows ${source.name}. Right-click to change or unlink.`
                  : 'Follows a modulator this patch no longer has. Right-click to unlink.'
              }
            >
              {source?.kind === 'envelope' ? '⌒' : '∿'} {source ? source.name : 'missing modulator'}
            </span>
          )}
          <span className="shrink-0 font-mono text-[11px] text-muted-foreground tabular-nums">
            {format(def, real)}
          </span>
        </div>
        <div className="relative">
          <Slider
            min={0}
            max={1}
            step={0.001}
            value={[t]}
            onValueChange={(v) => onChange?.(first(v))}
          />
          {mark !== null && (
            <div
              aria-hidden
              className="pointer-events-none absolute top-1/2 h-3.5 w-0.5 -translate-x-1/2 -translate-y-1/2 rounded bg-primary"
              style={{ left: `${mark * 100}%` }}
            />
          )}
          {mapped?.armed && mapped.knob !== null && (
            <div
              aria-hidden
              className="pointer-events-none absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full border border-muted-foreground"
              style={{ left: `${mapped.knob * 100}%` }}
            />
          )}
        </div>
        {link && source && (
          <div className="flex items-center gap-2 pl-3">
            <span className="w-14 shrink-0 text-right font-mono text-[10px] text-muted-foreground tabular-nums">
              {format(def, denormalise(def, Math.min(link.lo, link.hi)))}
            </span>
            <Slider
              min={0}
              max={1}
              step={0.001}
              minStepsBetweenValues={1}
              value={[Math.min(link.lo, link.hi), Math.max(link.lo, link.hi)]}
              onValueChange={(v) => {
                if (Array.isArray(v)) c.onLink(def.id, link.source, v[0], v[1]);
              }}
              className="flex-1"
            />
            <span className="w-14 shrink-0 font-mono text-[10px] text-muted-foreground tabular-nums">
              {format(def, denormalise(def, Math.max(link.lo, link.hi)))}
            </span>
          </div>
        )}
      </ContextMenuTrigger>
      <ContextMenuContent className="w-52">
        <ContextMenuGroup>
          <ContextMenuLabel>{def.name}</ContextMenuLabel>
        </ContextMenuGroup>
        <ContextMenuSeparator />
        {linkable && (
          <>
            <ContextMenuSub>
              <ContextMenuSubTrigger disabled={arrangement}>Link to</ContextMenuSubTrigger>
              <ContextMenuSubContent>
                {own.map(linkItem)}
                {globals.length > 0 && (
                  <>
                    {own.length > 0 && <ContextMenuSeparator />}
                    <ContextMenuGroup>
                      <ContextMenuLabel className="text-[11px] font-normal text-muted-foreground">
                        Global
                      </ContextMenuLabel>
                    </ContextMenuGroup>
                    {globals.map(linkItem)}
                  </>
                )}
                {modulators.length > 0 && <ContextMenuSeparator />}
                {NEW_ITEMS.map(({ kind, label }) => (
                  <ContextMenuItem
                    key={kind}
                    onClick={() =>
                      link
                        ? c.onLinkNew(def.id, kind, link.lo, link.hi)
                        : c.onLinkNew(def.id, kind, ...around(t))
                    }
                  >
                    {label}
                  </ContextMenuItem>
                ))}
              </ContextMenuSubContent>
            </ContextMenuSub>
            <ContextMenuItem disabled={!link} onClick={() => c.onUnlink(def.id)}>
              Unlink
            </ContextMenuItem>
            {arrangement && (
              <ContextMenuGroup>
                <ContextMenuLabel className="text-[11px] font-normal text-muted-foreground">
                  The arrangement's controls follow no modulator yet.
                </ContextMenuLabel>
              </ContextMenuGroup>
            )}
            <ContextMenuSeparator />
          </>
        )}
        <ContextMenuSub>
          <ContextMenuSubTrigger>Control</ContextMenuSubTrigger>
          <ContextMenuSubContent className="max-h-80 overflow-y-auto">
            {groupKnobs(c.midi.knobs).map(([where, knobs]) => (
              <Fragment key={where}>
                <ContextMenuGroup>
                  <ContextMenuLabel className="text-[11px] font-normal text-muted-foreground">
                    {where}
                  </ContextMenuLabel>
                </ContextMenuGroup>
                {knobs.map((k) => (
                  <ContextMenuItem key={k.id} onClick={() => c.onMapMidi(def.id, k.id)}>
                    {k.name}
                    {k.relative ? ' ∞' : ''}
                    {mapped?.control === k.id ? ' ✓' : ''}
                  </ContextMenuItem>
                ))}
              </Fragment>
            ))}
            {c.midi.knobs.length === 0 && (
              <ContextMenuGroup>
                <ContextMenuLabel className="text-[11px] font-normal text-muted-foreground">
                  No knobs known yet. Turn one, or name them in Settings.
                </ContextMenuLabel>
              </ContextMenuGroup>
            )}
            <ContextMenuSeparator />
            <ContextMenuItem onClick={() => c.onLearn(def.id)}>Learn by touch</ContextMenuItem>
            <ContextMenuItem disabled={!mapped} onClick={() => c.onForgetMidi(def.id)}>
              None
            </ContextMenuItem>
          </ContextMenuSubContent>
        </ContextMenuSub>
      </ContextMenuContent>
    </ContextMenu>
  );
}

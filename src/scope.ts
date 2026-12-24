/**
 * The facets scopes, built from the Rust parameter table at runtime.
 *
 * This is the payoff of keeping the parameter table as data. Nothing here
 * knows what a grain is. It reads the table, maps each taper to a control
 * kind, and hands facets a schema. Adding a parameter in Rust adds a control
 * here with no change to this file.
 *
 * Taper is doing two jobs, as designed: it says how a position maps to a
 * value, and it says what the control should look like. Stepped becomes a
 * selector rather than a slider, because interpolating between enum values
 * produces a number that means nothing.
 *
 * **Scopes follow nodes.** A node is what the work area draws as a card and
 * the inspector shows when it is selected. Most nodes are one table prefix.
 * The `material` prefix is Sample, the plain-playback generator; the files it
 * and Granular read are materials, with their own octave and trim, outside the
 * table. See `guidance/projects/shard/design/panel-layout.md`.
 *
 * **Two views of each node.** The inspector draws the full scope; the
 * work-area card draws the summary, which is the same operator folded down to
 * its material and its level. Both are built here from the same rows, so a
 * card is never a separate control with its own behaviour: its level links to
 * an LFO and takes a MIDI knob exactly as the inspector's does. Choosing which
 * rows a summary shows belongs in facets itself, once a second app wants it.
 */
import { type PropertySchema, registerFieldRenderer, registerScope } from '@preset.nz/facets';
import {
  ARRANGEMENT_PREFIX,
  denormalise,
  format,
  type NodeCategory,
  type NodeWords,
  normalise,
  type ParamInfo,
  setParam,
  TRACK_PREFIX,
} from '@/audio';
import { MaterialField } from '@/components/MaterialPicker';
import { ParamRow } from '@/components/ParamRow';

/** Where a node's card sits in the work area. */
export type Lane = 'generate' | 'process' | 'master';

/**
 * Which level a node belongs to: the patch, edited in sound scaping, or the
 * arrangement over it, edited in the tracker (Georg, 2026-09-26). Between
 * them is the selected track, which has effects and nothing else (epic 65).
 */
export type Layer = 'patch' | 'track' | 'arrangement';

/** What a level's ids start with. */
const LAYER_PREFIX: Record<Layer, string> = {
  patch: '',
  track: TRACK_PREFIX,
  arrangement: ARRANGEMENT_PREFIX,
};
export const prefixOf = (layer: Layer): string => LAYER_PREFIX[layer];

/**
 * In signal order. Generators make sound and are summed; processes shape it
 * (Georg, 2026-09-14: generators are not processes, so they get their own).
 * There is no pre-process lane: trim and octave belong to each material, and
 * are edited from the Materials tree.
 */
export const LANES: Array<{ id: Lane; label: string }> = [
  { id: 'generate', label: 'Generators' },
  { id: 'process', label: 'Process' },
  { id: 'master', label: 'Master' },
];

/**
 * The tracker's lanes: the same three, with the patches where the generators
 * were (Georg, 2026-09-26: *"generators replaced with patches, which will
 * become tracks in the future"*).
 */
export const ARRANGEMENT_LANES: Array<{ id: Lane; label: string }> = [
  { id: 'generate', label: 'Patches' },
  { id: 'process', label: 'Process' },
  { id: 'master', label: 'Master' },
];

export interface NodeInfo {
  id: string;
  /** What the node is called. Rust's: its kind's declaration (`setNodeWords`). */
  readonly label: string;
  /** One sentence on what it does, also from its kind. Empty until the words load. */
  readonly summary: string;
  layer: Layer;
  /** Null for a node with no card: Tape, which lives in Settings. */
  lane: Lane | null;
  /**
   * The table prefix its switch, level and presets use, such as `grain`. Null
   * when it has none of its own.
   */
  table: string | null;
  /** Whether a parameter id is one of this node's rows. */
  owns: (id: string) => boolean;
  /**
   * The patch's own settings rather than a node that makes or shapes sound.
   * Drawn as a card, but never listed or added as a generator.
   */
  setting?: boolean;
  /**
   * Set for a palette effect: instance `n` of `kind`, whose rows are
   * `fx.<n>.<kind>.<param>`. These nodes are drawn from the chain's order, not
   * from the node list's order.
   */
  fx?: { n: number; kind: string };
}

let nodeWords = new Map<string, NodeWords>();
let categoryList: NodeCategory[] = [];

/** Takes the category list from Rust, in the order the Add menus show it. */
export function setNodeCategories(list: NodeCategory[]): void {
  categoryList = list;
}

/** The categories, in menu order. */
export const nodeCategoryList = (): NodeCategory[] => categoryList;

/** The category a kind declares, or undefined when it has none. */
export function categoryOfKind(kind: string): string | undefined {
  return nodeWords.get(kind)?.category ?? undefined;
}

/** Takes the words from Rust, once, before any node is drawn. */
export function setNodeWords(list: NodeWords[]): void {
  nodeWords = new Map(list.map((w) => [w.id, w]));
}

/**
 * The kind a node's id names: the arrangement's filter is a `filter` and its
 * output the `master`; the rest are their own id.
 */
export function kindOfNode(id: string): string {
  if (!id.startsWith(ARRANGEMENT_PREFIX)) return id;
  const table = id.slice(ARRANGEMENT_PREFIX.length);
  return table === 'amp' ? 'master' : table;
}

/** A node's layout facts with its words read from its kind, when asked. */
function withWords(kind: string, n: Omit<NodeInfo, 'label' | 'summary'>): NodeInfo {
  return {
    ...n,
    get label() {
      return nodeWords.get(kind)?.label ?? '';
    },
    get summary() {
      return nodeWords.get(kind)?.summary ?? '';
    },
  };
}

const under = (prefix: string) => (id: string) => id.startsWith(`${prefix}.`);

/**
 * The nodes a material is wired into, by node id (Georg, 2026-09-15). Each
 * reads its own; `src-tauri/src/materials.rs` holds the same two names.
 */
export const READS_MATERIAL: ReadonlySet<string> = new Set(['material', 'grain']);

/** Every node, in work-area order: each lane's cards in signal order. */
export const NODES: NodeInfo[] = [
  // The patch's settings, before the generators (Georg, 2026-09-27: "isn't
  // it before the generator, a setting for the patch?"), in the Generators
  // lane rather than a column of its own. Trial and error; may move.
  withWords('patch', {
    layer: 'patch',
    id: 'patch',
    lane: 'generate',
    table: 'patch',
    owns: under('patch'),
    setting: true,
  }),
  withWords('material', {
    layer: 'patch',
    id: 'material',
    lane: 'generate',
    table: 'material',
    owns: under('material'),
  }),
  withWords('grain', {
    layer: 'patch',
    id: 'grain',
    lane: 'generate',
    table: 'grain',
    owns: under('grain'),
  }),
  withWords('fm', {
    layer: 'patch',
    id: 'fm',
    lane: 'generate',
    table: 'fm',
    owns: under('fm'),
  }),
  // The fourth generator (epic 48): noise, its kind picked by Colour.
  withWords('noise', {
    layer: 'patch',
    id: 'noise',
    lane: 'generate',
    table: 'noise',
    owns: under('noise'),
  }),
  // The fifth generator (row 59): sparse random clicks, a tick to crackle.
  withWords('dust', {
    layer: 'patch',
    id: 'dust',
    lane: 'generate',
    table: 'dust',
    owns: under('dust'),
  }),
  // The process lane's effects are the palette's: drawn from the chain's
  // order, below (`fxNodes`, `fxChain`), after the envelope, the filter and
  // the ladder, which stay fixed.
  withWords('env', {
    layer: 'patch',
    id: 'env',
    lane: 'process',
    table: 'env',
    owns: under('env'),
  }),
  // Before the effects, as a synth's filter is (Georg, 2026-10-15), so a
  // drive or a crusher after it is heard; it was after them, on the master.
  withWords('filter', {
    layer: 'patch',
    id: 'filter',
    lane: 'process',
    table: 'filter',
    owns: under('filter'),
  }),
  // After the filter (epic 36, story 3): a driven 4-pole low-pass that
  // self-oscillates. The patch only; the arrangement keeps its one filter.
  withWords('ladder', {
    layer: 'patch',
    id: 'ladder',
    lane: 'process',
    table: 'ladder',
    owns: under('ladder'),
  }),
  withWords('amp', { layer: 'patch', id: 'amp', lane: 'master', table: 'amp', owns: under('amp') }),
  // The tape's feel, in Settings (Georg, 2026-09-14). Brake and reverse are
  // played from the header and slow every track, so they are the
  // arrangement's rows (`arrangement.tape.*`) and drawn on no card.
  withWords('tape', {
    layer: 'patch',
    id: 'tape',
    lane: null,
    table: null,
    owns: under('tape'),
  }),
];

const arrangementNode = (node: string, lane: Lane): NodeInfo => {
  const table = `arrangement.${node}`;
  const id = table;
  return withWords(kindOfNode(id), { layer: 'arrangement', id, lane, table, owns: under(table) });
};

/**
 * The arrangement's nodes, in the tracker's lanes. The tracks' faders, and
 * a drums track's kit, are per track and not rows of this table, so the
 * Patches lane draws them itself, one card per track. The crusher has no envelope here, since the
 * arrangement has no pass for one to follow.
 */
export const ARRANGEMENT_NODES: NodeInfo[] = [
  // No Drums card: each drums track's switch, fader, tune and decay are its
  // own card in the Patches lane, beside the melody tracks' (epic 28, story d).
  arrangementNode('filter', 'master'),
  arrangementNode('amp', 'master'),
];

/** The selected track's effects, once the table is known (`registerParamScope`). */
export const TRACK_NODES: NodeInfo[] = [];

const NODES_OF: Record<Layer, NodeInfo[]> = {
  patch: NODES,
  track: TRACK_NODES,
  arrangement: ARRANGEMENT_NODES,
};
const everyNode = () => [...NODES, ...TRACK_NODES, ...ARRANGEMENT_NODES];

export interface ParamValues {
  [id: string]: number;
}

/** Each table's rows against its own values, as one map by id. */
export function valuesById(tables: ParamInfo[][], values: number[][]): ParamValues {
  const out: ParamValues = {};
  tables.forEach((defs, t) => {
    defs.forEach((d, i) => {
      out[d.id] = values[t][i];
    });
  });
  return out;
}

export function nodeById(id: string): NodeInfo | null {
  return everyNode().find((n) => n.id === id) ?? null;
}

/** How many effects a chain can hold. `ORDER_LEN` in Rust. */
export const FX_ORDER_LEN = 16;

/** `fx.3.chorus.on`, at any level: instance 3 of the chorus. */
const FX_SWITCH = /^(track\.|arrangement\.)?fx\.(\d+)\.([a-z]+)\.on$/;

/**
 * A row's id as the table first names it, for looking up what it means: the
 * `arrangement.` or `track.` prefix and an effect's `fx.<n>.` both come off, so
 * `arrangement.fx.3.chorus.type` is `chorus.type`.
 */
export function templateId(id: string): string {
  return id.replace(/^(track|arrangement)\./, '').replace(/^fx\.\d+\./, '');
}

/**
 * Every effect instance the table holds, as nodes, from their switch rows.
 * Whether one is in the chain is a different question (`fxChain`).
 */
export function fxNodes(defs: ParamInfo[], layer: Layer): NodeInfo[] {
  const out: NodeInfo[] = [];
  for (const d of defs) {
    const m = FX_SWITCH.exec(d.id);
    if (!m) continue;
    if ((m[1] ?? '') !== prefixOf(layer)) continue;
    const table = d.id.slice(0, -'.on'.length);
    out.push(
      withWords(m[3], {
        layer,
        id: table,
        lane: 'process',
        table,
        owns: under(table),
        fx: { n: Number(m[2]), kind: m[3] },
      }),
    );
  }
  return out;
}

/**
 * The effects in a level's chain, first to run first, read from the order
 * rows as the engine reads them: an empty position is skipped, an effect
 * named twice is drawn once, and a number with no effect is ignored.
 */
export function fxChain(values: ParamValues, layer: Layer): NodeInfo[] {
  const prefix = prefixOf(layer);
  const all = NODES_OF[layer];
  const seen = new Set<number>();
  const out: NodeInfo[] = [];
  for (let p = 0; p < FX_ORDER_LEN; p++) {
    const v = Math.round(values[`${prefix}fx.order.${p}`] ?? 0);
    if (!Number.isFinite(v) || v < 1) continue;
    const n = v - 1;
    if (seen.has(n)) continue;
    const node = all.find((x) => x.fx?.n === n);
    if (!node) continue;
    seen.add(n);
    out.push(node);
  }
  return out;
}

/** The kinds of effect that can be added, once each, in the pool's order. */
export function fxKinds(defs: ParamInfo[]): Array<{ kind: string; label: string }> {
  const seen = new Set<string>();
  const out: Array<{ kind: string; label: string }> = [];
  for (const node of fxNodes(defs, 'patch')) {
    if (!node.fx || seen.has(node.fx.kind)) continue;
    seen.add(node.fx.kind);
    out.push({ kind: node.fx.kind, label: node.label });
  }
  return out;
}

/** Which of a node's two scopes: the inspector's, or the card's. */
export type NodeView = 'full' | 'summary';

/** The facets scope key for one view of one node. */
export function scopeKeyFor(node: string, view: NodeView = 'full'): string {
  return view === 'full' ? `shard.params.${node}` : `shard.params.${node}.summary`;
}

/** A node's on/off switch, when the table gives it one: `grain.on`. */
export function switchIdOf(defs: ParamInfo[], node: NodeInfo): string | null {
  if (!node.table) return null;
  const id = `${node.table}.on`;
  return node.owns(id) && defs.some((p) => p.id === id) ? id : null;
}

/** A node's level, per the parameter pattern: Gain for a generator, Mix for an effect. */
export function levelIdOf(defs: ParamInfo[], node: NodeInfo): string | null {
  if (!node.table) return null;
  for (const suffix of ['gain', 'mix']) {
    const id = `${node.table}.${suffix}`;
    if (node.owns(id) && defs.some((p) => p.id === id)) return id;
  }
  return null;
}

/** The rows the inspector draws for a node: everything it owns but its switch. */
export function rowsOf(defs: ParamInfo[], node: NodeInfo): ParamInfo[] {
  const sw = switchIdOf(defs, node);
  return defs.filter((p) => node.owns(p.id) && p.id !== sw);
}

/**
 * A two-step row from 0 to 1 is a yes or no, not a choice of two, unless its
 * steps have names: `chorus.type` is Chorus or Ensemble, not on or off.
 */
export function isSwitch(p: ParamInfo): boolean {
  return (
    p.taper === 'stepped' &&
    p.steps === 2 &&
    p.min === 0 &&
    p.max === 1 &&
    p.step_names.length === 0
  );
}

function fieldFor(p: ParamInfo) {
  const base = { id: p.id, path: p.id, label: p.name };

  if (isSwitch(p)) {
    return { ...base, kind: 'checkbox' as const };
  }

  if (p.taper === 'stepped') {
    const n = Math.max(1, p.steps ?? 1);
    const names = p.step_names.length > 0 ? p.step_names : null;
    return {
      ...base,
      kind: 'select' as const,
      // Option values are the real stepped values, not indices. `read` hands
      // facets the rounded real value, so an index only matched while every
      // stepped range started at zero; octave runs from −2 to +2. Steps are
      // assumed whole, which every stepped row in the table is.
      options: Array.from({ length: n }, (_, i) => {
        const real = Math.round(p.min + ((p.max - p.min) * i) / Math.max(1, n - 1));
        return { value: String(real), label: names?.[i] ?? format(p, real) };
      }),
    };
  }

  // A custom kind, so the row can draw its value, its link and its moving
  // mark. facets looks renderers up by string and passes the whole field
  // through, so the extra props ride along untouched.
  return {
    ...base,
    kind: 'param' as const,
    def: p,
  };
}

/**
 * The schema for one view of a node. Untitled: the header carries the name.
 * A generator that reads a material leads with its picker in both views.
 */
export function buildSchema(defs: ParamInfo[], node: NodeInfo, view: NodeView): PropertySchema {
  const level = levelIdOf(defs, node);
  // A card folds to the level; a node with none, such as Patch, to its first row.
  const all = rowsOf(defs, node);
  const summary = level ?? all[0]?.id ?? null;
  const rows = all.filter((p) => view === 'full' || p.id === summary);
  const picker = READS_MATERIAL.has(node.id)
    ? [{ kind: 'material', id: `${node.id}.wire`, path: `${node.id}.wire`, node: node.id }]
    : [];
  return {
    version: 1,
    groups: [{ id: node.id, rows: [...picker, ...rows.map((p) => fieldFor(p))] }],
  };
}

/**
 * Register every node's scope. `selection` is the current values object;
 * `ctx` carries the definitions, links and heard values for the rows.
 */
export function registerParamScope(defs: ParamInfo[]) {
  const byId = new Map(defs.map((d) => [d.id, d]));
  registerFieldRenderer('param', ParamRow);
  registerFieldRenderer('material', MaterialField);

  // The pool's instances join the node lists once the table is known.
  for (const layer of ['patch', 'track', 'arrangement'] as const) {
    const nodes = NODES_OF[layer];
    if (!nodes.some((n) => n.fx)) nodes.push(...fxNodes(defs, layer));
  }

  for (const node of everyNode()) {
    for (const view of ['full', 'summary'] as const) {
      registerScope<ParamValues, Record<string, unknown>>(scopeKeyFor(node.id, view), {
        schema: buildSchema(defs, node, view),

        read: (values) => {
          const out: Record<string, unknown> = {};
          for (const d of defs) {
            const v = values[d.id] ?? d.default;
            out[d.id] = isSwitch(d)
              ? v >= 0.5
              : d.taper === 'stepped'
                ? String(Math.round(v))
                : normalise(d, v);
          }
          return out;
        },

        write: (path, value) => {
          const d = byId.get(path);
          if (!d) return;
          const real = isSwitch(d)
            ? value
              ? 1
              : 0
            : d.taper === 'stepped'
              ? Number(value)
              : denormalise(d, Number(value));
          void setParam(d.id, real);
        },
      });
    }
  }
}

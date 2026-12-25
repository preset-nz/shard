/**
 * The bridge to the audio engine.
 *
 * Nothing here carries audio. Parameter writes go one way, meters and
 * precomputed waveform peaks come back. If a call takes a few milliseconds
 * the engine does not care: it reads a slightly older value from an atomic
 * bank and keeps running.
 *
 * The parameter table lives in Rust. This module asks for it rather than
 * duplicating it, so adding a parameter there adds a control here.
 */
import type { Curve, CurvePoint } from '@preset.nz/math';
import { invoke } from '@tauri-apps/api/core';

export type Taper = 'linear' | 'exponential' | 'bipolar' | 'stepped';

export interface ParamInfo {
  id: string;
  name: string;
  /** One sentence for the row's tooltip. */
  description: string;
  min: number;
  max: number;
  default: number;
  taper: Taper;
  steps: number | null;
  /** Names for the steps, one each, when they are choices; empty otherwise. */
  step_names: string[];
  unit: string;
  smooth_ms: number;
}

/**
 * What Play plays. `timeline`: every track, from the playhead to the end of
 * the song, round the loop region, or once through it. `patch`: the current
 * patch alone, its note held for ever over the sample looping, or one pass
 * from the trim start to the trim end, after which the transport stops by
 * itself. Session state, never an edit: no undo step, not in the document.
 */
export type PlayMode = { timeline: 'song' | 'loop' | 'once' } | { patch: 'loop' | 'once' };

export interface Meters {
  peak: number;
  /** The limiter's lowest gain since the last poll; one means it did nothing. */
  reduction: number;
  grains: number;
  playing: boolean;
  /** What Play plays, as the backend holds it. */
  play_mode: PlayMode;
  /** The place in the song, in ticks: the playhead while stopped. */
  song_tick: number;
  /**
   * Each track's step, in the tracks' order, from zero, or -1 while the
   * transport is off: a melody track's and a drums track's alike.
   */
  steps: number[];
  /** Where the current patch's plain playback has reached, 0 to 1. */
  playhead: number;
  /** True while one grain is being played on its own. */
  auditioning: boolean;
  /**
   * Whether the tape is running backwards — not whether the button is down.
   * A tap keeps this true for the flick time after you let go, which is what
   * the button lights from.
   */
  reversing: boolean;
  /** The slowest audio block since the last poll, in microseconds. */
  block_us: number;
  /** What the device allows for one block, in microseconds. Past it is a dropout. */
  block_budget_us: number;
  /**
   * Allocator calls inside the audio callback since launch. Counted in debug
   * builds only; a release build has no guard and always reports zero.
   */
  audio_allocs: number;
  /** Each track's mute and solo, in the tracks' order, as pressed and as heard. */
  mix: MixState[];
}

/**
 * A track's mute and solo. `mute` and `solo` are what was pressed;
 * `heard_mute` and `heard_solo` what the engine applies. They differ while a
 * press waits for the next bar. Mute wins: a muted track is silent even when
 * soloed, and any solo silences every track not soloed.
 */
export interface MixState {
  mute: boolean;
  solo: boolean;
  heard_mute: boolean;
  heard_solo: boolean;
}

/** Whether track `i` is heard under the applied mutes and solos. */
export function audible(mix: MixState[], i: number): boolean {
  const m = mix[i];
  if (!m) return true;
  const anySolo = mix.some((x) => x.heard_solo);
  return !m.heard_mute && (m.heard_solo || !anySolo);
}

export interface SourceInfo {
  name: string;
  seconds: number;
  /** snake_case, like every other field: nothing here renames on the wire. */
  sample_rate: number;
  peaks: number[];
}

/**
 * One grain, as the engine spawned it.
 *
 * A grain is an event, not an object with a lifetime — the pool reuses its
 * slots and stopping destroys every live one. What the inspector shows is a
 * log of spawns. These six numbers are the whole of a grain, which is why any
 * entry can be handed straight back to `auditionGrain` and heard again.
 */
export interface GrainInfo {
  /** 0 to 1 across the whole source, trim already accounted for. */
  position: number;
  /** Samples per output sample. Negative means it ran backwards. */
  rate: number;
  /** Length in samples. */
  len: number;
  /** 0 hard left, 1 hard right. */
  pan: number;
  /** Index into the `grain.window` row's `step_names`. */
  window: number;
  /** Spawn number since the engine started. Strictly increasing. */
  seq: number;
}

export const paramDefs = () => invoke<ParamInfo[]>('param_defs');
/** A node kind's words, as Rust declares them (`node_words`). */
export interface NodeWords {
  id: string;
  label: string;
  summary: string;
  /** What it is to someone browsing (`sample`, `filter`…); null when nobody picks it from a list. */
  category: string | null;
}

/** A category an Add menu groups kinds under. */
export interface NodeCategory {
  id: string;
  label: string;
}

/** The categories in menu order, from Rust's one list. */
export const nodeCategories = () => invoke<NodeCategory[]>('node_categories');

/** What each node kind is called and does, from Rust's kind declarations. */
export const nodeWords = () => invoke<NodeWords[]>('node_words');
export const getParams = () => invoke<number[]>('get_params');

/**
 * Every id of the level above the patch starts with this: the arrangement's
 * chain, the patch's fader and the limiter. They live in their own table in
 * Rust, so a patch load leaves them alone (`design/arrangement-layer.md`).
 */
export const ARRANGEMENT_PREFIX = 'arrangement.';
export const isArrangement = (id: string) => id.startsWith(ARRANGEMENT_PREFIX);
export const arrangementDefs = () => invoke<ParamInfo[]>('arrangement_defs');
export const getArrangement = () => invoke<number[]>('get_arrangement');

/**
 * Every id of the selected track's own effects starts with this (epic 65):
 * `track.fx.0.reverb.mix` is that track's reverb, whichever track it is. The
 * values are defaults, and its chain empty, while no track is selected.
 */
export const TRACK_PREFIX = 'track.';
export const isTrack = (id: string) => id.startsWith(TRACK_PREFIX);
export const trackDefs = () => invoke<ParamInfo[]>('track_defs');
export const getTrack = () => invoke<number[]>('get_track');
/** The same as its effects last heard them, global LFOs included. */
export const getTrackHeard = () => invoke<number[]>('get_track_heard');

/** Set a value in whichever table owns it, by its id. A track's rows go with the patch's. */
export const setParam = (id: string, value: number) =>
  isArrangement(id)
    ? invoke<void>('set_arrangement_param', { id, value })
    : invoke<void>('set_param', { id, value });

/**
 * The generators the current patch holds, by node id, in table order. A
 * generator is in the patch while its node is; its switch only mutes it, so
 * presence never comes from `<id>.on`. Polled, like the values.
 */
export const listGenerators = () => invoke<string[]>('generators');
/** Adds a generator to the current patch, switched on. One step of Undo. */
export const addGenerator = (kind: string) => invoke<boolean>('add_generator', { kind });
/** Takes a generator out of the current patch. Undo brings it back as it was. */
export const removeGenerator = (kind: string) => invoke<boolean>('remove_generator', { kind });

/** Which level's chain a palette command acts on; `track` is the selected track's. */
export type ChainLevel = 'patch' | 'track' | 'arrangement';

/**
 * The palette (`design/effect-palette.md`): add an effect to the end of a
 * level's chain, take one out, or move one a place. The order is held in the
 * Rust bank, so the answer arrives with the next poll. `n` is the instance
 * number in `fx.<n>.<kind>.<param>`.
 */
export const fxAdd = (layer: ChainLevel, kind: string) => invoke<number>('fx_add', { layer, kind });
export const fxRemove = (layer: ChainLevel, n: number) => invoke<void>('fx_remove', { layer, n });
/** Answers the instance the effect plays afterwards, or null at an end. */
export const fxMove = (layer: ChainLevel, n: number, by: number) =>
  invoke<number | null>('fx_move', { layer, n, by });

/**
 * Undo and redo (`design/undo.md`): step back or forward one edit. Each answers
 * with the name of what it undid or redid, or null when there was nothing.
 * The values arrive with the next poll; the tracker and the modulation are
 * fetched again by the caller.
 */
/** Every patch parameter back to its default: the sound only. One step of Undo. */
export const resetSound = () => invoke<boolean>('reset_sound');

/** A patch as the scene view lists it (epic 10). */
export interface PatchInfo {
  /** Runtime id, for `selectPatch`. Never saved. */
  id: number;
  name: string;
  /** The patch the engine plays and every patch command acts on. */
  current: boolean;
  /** Whether any track plays it. */
  played: boolean;
  /** Looping on its own over the mix: selected, and played by no track. */
  auditioned: boolean;
  /** Whether Delete may take it: not the last patch, and played by no track. */
  deletable: boolean;
}

/** The session's patches, in order. */
export const listPatches = () => invoke<PatchInfo[]>('patches');
/**
 * New Patch: a patch at its defaults, made current. One step of Undo. Rust
 * emits `document-opened` afterwards, so the panels read everything again.
 */
export const newPatch = () => invoke<number>('new_patch');
/**
 * Select a patch: it becomes current, and loops on its own while no track
 * plays it. Not an edit, and no track's patch changes. Followed by
 * `document-opened` when the current patch changed.
 */
export const selectPatch = (id: number) => invoke<void>('select_patch', { id });
/**
 * Select a track: a melody track's patch becomes current and nothing is
 * auditioned; a drums track leaves the current patch alone. Not an edit.
 * Followed by `document-opened` when the current patch changed.
 */
export const selectTrack = (track: number) => invoke<void>('select_track', { track });
/**
 * Add Track: a melody track at the end, playing the current patch, "Add
 * Track"; with `drums`, a drums track switched on with an empty grid, "Add
 * Drums". One step of Undo. Answers its place.
 */
export const addTrack = (drums: boolean) => invoke<number>('add_track', { drums });
/**
 * Remove Track: one step of Undo, "Remove Track 2" or "Remove Drums 1".
 * Refused for the last melody track.
 */
export const removeTrack = (track: number) => invoke<void>('remove_track', { track });
/** Add Lane: a lane at the end of a drums track's grid, "Add Lane". Answers its place. */
export const addLane = (track: number) => invoke<number>('add_lane', { track });
/** Remove Lane: the lane and its hits, "Remove Kick". */
export const removeLane = (track: number, lane: number) =>
  invoke<void>('remove_lane', { track, lane });
/** Rename Lane: "Rename Lane". Answers whether the name changed. */
export const renameLane = (track: number, lane: number, name: string) =>
  invoke<boolean>('rename_lane', { track, lane, name });
/** Move Lane a place earlier (`by` below zero) or later: "Move Kick". Answers its new place, or null at an end. */
export const moveLane = (track: number, lane: number, by: number) =>
  invoke<number | null>('move_lane', { track, lane, by });
/**
 * Mutes a track, or unmutes it: on the next bar while playing and at once
 * while stopped. Flipped in Rust, so a second press before the bar always
 * cancels the first. Not an edit: no undo step, and the session stays saved.
 * Saved with the session all the same. Answers every track's mix.
 */
export const toggleTrackMute = (track: number) =>
  invoke<MixState[]>('toggle_track_mute', { track });
/** Solos a track, or unsolos it, the same way. */
export const toggleTrackSolo = (track: number) =>
  invoke<MixState[]>('toggle_track_solo', { track });

/**
 * The patch a track plays (its *Plays* picker). One step of Undo, "Set
 * Plays". Reread the tracker and `listPatches` afterwards; with that track
 * selected Rust also emits `document-opened`, because the current patch
 * follows it.
 */
export const setTrackPatch = (track: number, id: number) =>
  invoke<void>('set_track_patch', { track, id });
/**
 * Which track ducks track `track`, by its place, or none (roadmap row 41):
 * one step of Undo, "Set Ducked By". A track can't be ducked by itself.
 * Answers with the tracker as it now is.
 */
export const setTrackDuck = (track: number, key: number | null) =>
  invoke<Tracker>('set_track_duck', { track, key });
/**
 * What lane `lane` of drums track `track` plays, both by place (epic 49,
 * story d): a drum by its kind, or `material` and a material's id. One step
 * of Undo, "Set Plays". Answers with the tracker as it now is.
 */
export const setLanePlays = (track: number, lane: number, kind: string, material: number | null) =>
  invoke<Tracker>('set_lane_plays', { track, lane, kind, material });

/**
 * Rename a track. One step of Undo, "Rename Track". An empty name, or the
 * track's place ("Track 2"), clears it back to its place; a name another
 * track has, by name or place, is refused. Answers the tracker as it now is.
 */
export const renameTrack = (track: number, name: string) =>
  invoke<Tracker>('rename_track', { track, name });

/**
 * Rename a patch. One step of Undo, "Rename Patch 2"; an empty or unchanged
 * name makes none. Answers whether it changed. Reread `listPatches` after.
 */
export const renamePatch = (id: number, name: string) =>
  invoke<boolean>('rename_patch', { id, name });
/**
 * Delete a patch. One step of Undo, "Delete Patch 2". Refused for the last
 * patch and one a track plays. When it was current, Rust emits
 * `document-opened`; reread `listPatches` either way.
 */
export const deletePatch = (id: number) => invoke<void>('delete_patch', { id });
/**
 * Duplicate a patch, straight after it, and make the copy current. One step
 * of Undo, "Duplicate Patch 2". Followed by `document-opened`.
 */
export const duplicatePatch = (id: number) => invoke<number>('duplicate_patch', { id });

export const meters = () => invoke<Meters>('meters');

/** A material as the tree and the inspector show it. */
export interface MaterialView {
  id: number;
  name: string;
  /** Where the WAV is. Null for the built-in drone. */
  path: string | null;
  /** The file is not where the document said it was. */
  missing: boolean;
  /** Whole octaves, −2 to +2. */
  octave: number;
  /** The window's ends, 0 to 1 of the file. */
  trim_start: number;
  trim_end: number;
  /** The note it sounds at, as a MIDI number (60 is C4), or null if unknown. */
  root: number | null;
  /** Stretches marked in the file, as fractions of it (roadmap row 49). */
  regions: Region[];
}

/** A marked stretch of a material, as fractions of the whole file. */
export interface Region {
  start: number;
  end: number;
}

/** Which material each generator reads, by node id. Null is silent. */
export interface Wires {
  material: number | null;
  grain: number | null;
}

/** The material pool in the tree's order, and what each generator reads. */
export interface MaterialsView {
  materials: MaterialView[];
  wires: Wires;
}

export const materials = () => invoke<MaterialsView>('materials');
/** A material's waveform. Rejects for one whose file could not be read. */
export const materialWave = (id: number) => invoke<SourceInfo>('material_wave', { id });

/**
 * `buckets` absolute peaks across the fractions `start` to `end` of a
 * material: what a zoomed waveform is drawn from. Peaks only; the webview
 * never sees a sample.
 */
export const materialPeaks = (id: number, start: number, end: number, buckets: number) =>
  invoke<number[]>('material_peaks', { id, start, end, buckets });
/** Decode a WAV and add it to the pool, whole and at its own pitch. A silent generator reads it. */
export const addMaterial = (path: string) => invoke<MaterialsView>('add_material', { path });
/** Put the built-in drone back in the pool after it was removed. */
export const addDrone = () => invoke<MaterialsView>('add_drone');
export const removeMaterial = (id: number) => invoke<MaterialsView>('remove_material', { id });
/** Wire a material into `material` (Sample) or `grain` (Granular). Null is silence. */
export const wireMaterial = (node: string, material: number | null) =>
  invoke<MaterialsView>('wire_material', { node, material });
/** Set a material's octave and trim. Tauri takes command arguments in camelCase. */
export const setMaterial = (
  id: number,
  octave: number,
  trimStart: number,
  trimEnd: number,
  root: number | null,
) => invoke<MaterialsView>('set_material', { id, octave, trimStart, trimEnd, root });

/** Mark a region by hand. Answers with the pool and the index it took. */
export const addRegion = (id: number, start: number, end: number) =>
  invoke<{ materials: MaterialsView; index: number }>('add_region', { id, start, end });
export const removeRegion = (id: number, index: number) =>
  invoke<MaterialsView>('remove_region', { id, index });
/** Move or resize a region. A drag is one undo step. */
export const setRegion = (id: number, index: number, start: number, end: number) =>
  invoke<MaterialsView>('set_region', { id, index, start, end });
/** Replace the regions with the ones the transients make. Sensitivity is 0 to 1. */
export const detectRegions = (id: number, sensitivity: number) =>
  invoke<MaterialsView>('detect_regions', { id, sensitivity });
/** Write a region to a new WAV in Materials and add it to the pool. */
export const extractRegion = (id: number, index: number) =>
  invoke<{ materials: MaterialsView; name: string }>('extract_region', { id, index });

/** Everything spawned since the last call. Drains, so poll it steadily. */
export const grainLog = () => invoke<GrainInfo[]>('grain_log');

/** Play one logged grain on its own. Rejects while the transport is running. */
export const auditionGrain = (g: GrainInfo) =>
  invoke<void>('audition_grain', {
    position: g.position,
    rate: g.rate,
    len: g.len,
    pan: g.pan,
    window: g.window,
  });

/**
 * Control position (0..1) to real value, mirroring the Rust table's taper.
 *
 * This is duplicated logic, and deliberately so: doing it here means a knob
 * drag is local arithmetic rather than a round trip per pixel. The Rust side
 * clamps everything it receives, so the worst a drift between the two can do
 * is make a control feel wrong, never put a bad value into the engine.
 */
export function denormalise(p: ParamInfo, t: number): number {
  const c = Math.min(1, Math.max(0, t));
  switch (p.taper) {
    case 'exponential':
      return p.min > 0 && p.max > 0 ? p.min * (p.max / p.min) ** c : p.min + (p.max - p.min) * c;
    case 'stepped': {
      const n = Math.max(1, p.steps ?? 1);
      const step = Math.min(n - 1, Math.floor(c * n));
      return p.min + (p.max - p.min) * (step / Math.max(1, n - 1));
    }
    default:
      return p.min + (p.max - p.min) * c;
  }
}

/** Real value back to control position. The inverse of `denormalise`. */
export function normalise(p: ParamInfo, v: number): number {
  const lo = Math.min(p.min, p.max);
  const hi = Math.max(p.min, p.max);
  const c = Math.min(hi, Math.max(lo, v));
  let t: number;
  if (p.taper === 'exponential' && p.min > 0 && p.max > 0) {
    t = Math.log(c / p.min) / Math.log(p.max / p.min);
  } else if (Math.abs(p.max - p.min) < 1e-9) {
    t = 0;
  } else {
    t = (c - p.min) / (p.max - p.min);
  }
  return Math.min(1, Math.max(0, t));
}

/** How a value is shown. Time and frequency get coarser as they get bigger. */
export function format(p: ParamInfo, v: number): string {
  if (p.taper === 'stepped') {
    const step = Math.round(v);
    return p.unit === 'oct' ? `${step > 0 ? '+' : ''}${step} oct` : String(step);
  }
  if (p.unit === '%') return `${Math.round(v * 100)}%`;
  if (p.unit === 'Hz') return v >= 100 ? `${Math.round(v)} Hz` : `${v.toFixed(1)} Hz`;
  if (p.unit === 'ms') return v >= 100 ? `${Math.round(v)} ms` : `${v.toFixed(1)} ms`;
  if (p.unit === 's') return v >= 10 ? `${v.toFixed(0)} s` : `${v.toFixed(1)} s`;
  if (p.unit === 'st') return `${v >= 0 ? '+' : ''}${v.toFixed(1)} st`;
  if (p.unit === 'dB') return `${v >= 0 ? '+' : ''}${v.toFixed(1)} dB`;
  return v.toFixed(2);
}

export interface LoadReport {
  applied: number;
  /** Ids in the file this build does not have. Usually a newer patch. */
  unknown: string[];
  sample_path: string | null;
  /** The patch named a sample that is no longer where it said it was. */
  sample_missing: boolean;
  /** A controller map the patch wanted and this Mac does not have. */
  map_missing: string | null;
  /** The file was an older format and upgraded as it opened. Nothing shows it yet. */
  upgraded: boolean;
  /** LFOs and links the engine could not use. They stay in the patch. */
  refused: Refused[];
}

/** Something in the patch's modulation the engine could not use. */
export interface Refused {
  /** A parameter id for a link, `lfo:<id>` for an LFO, `envelope:<id>` for an envelope. */
  id: string;
  reason: string;
}

/** What applying a preset did. `unknown` lists values and links it could not apply. */
export interface PresetReport {
  applied: number;
  unknown: string[];
  /** Values whose link followed an LFO in another patch: left unlinked. */
  other_patch: string[];
  /** Links the preset restored that the engine could not use. */
  refused: Refused[];
}

/** Node presets live in the patch; `node` is a section id such as `grain`. */
export const presetNames = (node: string) => invoke<string[]>('preset_names', { node });
export const savePreset = (node: string, name: string) =>
  invoke<void>('save_preset', { node, name });
export const updatePreset = (node: string, name: string) =>
  invoke<void>('update_preset', { node, name });
export const applyPreset = (node: string, name: string) =>
  invoke<PresetReport>('apply_preset', { node, name });

/** One LFO in the open patch. `id` is stable and never reused. */
export interface LfoRecord {
  id: number;
  name: string;
  /** Hz. */
  rate: number;
  /** One of `LfoLimits.shapes`, such as `smooth-random`. */
  shape: string;
  /** 0 to 1. */
  phase: number;
}

/**
 * One modulation envelope, a curve on the pass's clock. Its id shares the
 * LFOs' space. Called "Mod envelope" so it is not mistaken for the Envelope
 * node, which shapes the amplitude.
 */
export interface EnvelopeRecord {
  id: number;
  name: string;
  /** 'adsr': four points, sustain on the third, sliders; 'free': any curve. */
  mode: 'adsr' | 'free';
  /** x runs 0 to 1 across the note, or the pass. */
  curve: Curve;
}

/**
 * A curve as Rust hands it back: optional fields arrive as `null`, which the
 * curve editor's equality check and `adsrOf` do not expect.
 */
export function toCurve(v: unknown): Curve {
  const raw = (v ?? {}) as {
    points?: (CurvePoint & { tension?: number | null })[];
    sustain?: number | null;
  };
  const points = (raw.points ?? []).map(({ tension, ...p }) =>
    tension == null ? p : { ...p, tension },
  );
  return raw.sustain == null ? { points } : { points, sustain: raw.sustain };
}

export interface LinkRecord {
  /** The id of the LFO or envelope the parameter follows. */
  source: number;
  /**
   * The ends of the sweep, 0 to 1 of the parameter's range. An LFO's trough,
   * or an envelope at rest, lands on `lo`; the crest or the peak on `hi`.
   */
  lo: number;
  hi: number;
}

/** The open patch's LFOs and links, and what in them the engine refused. */
export interface ModulationView {
  lfos: LfoRecord[];
  envelopes: EnvelopeRecord[];
  /**
   * The global LFOs, beside the patches: any patch's link, or a track's
   * effect, may follow one, and all that do move together. Their ids share the patch's
   * modulators' space.
   */
  globals: LfoRecord[];
  /** By parameter id: the patch's, and the selected track's under `track.`. */
  links: Record<string, LinkRecord>;
  refused: Refused[];
}

export interface LfoLimits {
  shapes: string[];
  min_rate: number;
  max_rate: number;
}

/**
 * Anything a parameter can follow, as the link menu lists them: the patch's
 * LFOs, its envelopes, then the global LFOs, marked `global`.
 */
export interface Modulator {
  id: number;
  name: string;
  kind: 'lfo' | 'envelope';
  /** A global LFO, not the patch's own. */
  global: boolean;
}

export const modulatorsOf = (mod: ModulationView): Modulator[] => [
  ...mod.lfos.map((l) => ({ id: l.id, name: l.name, kind: 'lfo' as const, global: false })),
  ...mod.envelopes.map((e) => ({
    id: e.id,
    name: e.name,
    kind: 'envelope' as const,
    global: false,
  })),
  ...globalsOf(mod),
];

/** The global LFOs as modulators. */
export const globalsOf = (mod: ModulationView): Modulator[] =>
  mod.globals.map((l) => ({ id: l.id, name: l.name, kind: 'lfo' as const, global: true }));

/** What the link menu's New items add: a patch LFO, an envelope or a global LFO. */
export type NewModulator = Modulator['kind'] | 'global-lfo';

// Every modulation edit answers with the whole document, so the UI draws
// exactly what the engine now has.
export const modulation = () => invoke<ModulationView>('modulation');
export const lfoLimits = () => invoke<LfoLimits>('lfo_limits');
export const addLfo = () => invoke<ModulationView>('add_lfo');
/** A global LFO, beside the patches. It is last in the answer's `globals`. */
export const addGlobalLfo = () => invoke<ModulationView>('add_global_lfo');
/** Removes a patch's LFO or a global one, and every link that followed it. */
export const removeLfo = (id: number) => invoke<ModulationView>('remove_lfo', { id });
export const setLfo = (lfo: LfoRecord) => invoke<ModulationView>('set_lfo', { lfo });
export const addEnvelope = () => invoke<ModulationView>('add_envelope');
export const removeEnvelope = (id: number) => invoke<ModulationView>('remove_envelope', { id });
/**
 * `coalesce` is for streamed input, a slider or a keyboard nudge: consecutive
 * calls share one undo step. A discrete edit leaves it false.
 */
export const setEnvelope = (envelope: EnvelopeRecord, coalesce = false) =>
  invoke<ModulationView>('set_envelope', { envelope, coalesce });
/** A curve drag is one undo step: begin, apply per move, then end or cancel. */
export const envelopeGestureBegin = (id: number) => invoke<void>('envelope_gesture_begin', { id });
export const envelopeGestureApply = (envelope: EnvelopeRecord) =>
  invoke<ModulationView>('envelope_gesture_apply', { envelope });
export const envelopeGestureEnd = () => invoke<void>('envelope_gesture_end');
export const envelopeGestureCancel = () => invoke<ModulationView>('envelope_gesture_cancel');
export const linkParam = (id: string, source: number, lo: number, hi: number) =>
  invoke<ModulationView>('link_param', { id, source, lo, hi });
/** Link a parameter to a new LFO, envelope or global LFO, added for it: one undo step. */
export const linkNew = (id: string, kind: NewModulator, lo: number, hi: number) =>
  invoke<ModulationView>('link_new', { id, kind, lo, hi });
export const unlinkParam = (id: string) => invoke<ModulationView>('unlink_param', { id });

/** Every parameter as the engine last heard it, indexed as `getParams`. */
export const getHeard = () => invoke<number[]>('get_heard');

/** The envelope sampled across the trimmed window, for drawing. */
export const envelopeCurve = () => invoke<number[]>('envelope_curve');

/** One pass of the patch as sound scaping plays it, folded to peaks for drawing. */
export interface PatchPreview {
  /** Per column, lowest and highest across both channels. */
  min: number[];
  max: number[];
  /** The zoom window, folded the same way. */
  zoom_min: number[];
  zoom_max: number[];
  /** Where the zoom starts, 0 to 1 of the pass, and how long it is. */
  zoom_at: number;
  zoom_ms: number;
  seconds: number;
  /** The pass ran past the longest the preview draws, and was cut. */
  capped: boolean;
}
export const patchPreview = () => invoke<PatchPreview>('patch_preview');

/** Start or stop. Stopping clears the grain pool, so stop means stop. */
export const setPlaying = (playing: boolean) => invoke<void>('set_playing', { playing });

/** Chooses what Play plays. Answers with the mode now set. */
export const setPlayMode = (mode: PlayMode) => invoke<PlayMode>('set_play_mode', { mode });

/** What a take is recorded from: the master, or a track by its place in the order. */
export type RecordSource = 'master' | number;
/** What `recording` reports (epic 44). */
export interface RecordingState {
  active: boolean;
  source: RecordSource | null;
  /** Armed and still waiting for the first sound: nothing is being written. */
  armed: boolean;
  elapsed_seconds: number;
  /** Frames the disk could not keep up with. */
  dropped: number;
}
/** A finished take. It is in the materials list by the time this returns. */
export interface TakeInfo {
  path: string;
  seconds: number;
  dropped: number;
}
/** `armed` waits for the first sound over -50 dBFS and opens the take there. */
export const recordStart = (source: RecordSource, armed = false) =>
  invoke<RecordingState>('record_start', { source, armed });
/** Null when it was armed and no sound came: nothing was written. */
export const recordStop = () => invoke<TakeInfo | null>('record_stop');
export const recording = () => invoke<RecordingState>('recording');
/** Retitle File > Record Take and Arm Take: Stop Recording while a take runs, Disarm Take while armed. */
export const setRecordMenu = (active: boolean, armed: boolean) =>
  invoke<void>('set_record_menu', { active, armed });

/** One sixteenth of a track. */
export interface Step {
  /** Whether it triggers the patch. */
  on: boolean;
  /** Semitones from the sample, −24 to 24. Kept for a step that is off. */
  pitch: number;
  /**
   * How long its note is held, in sixteenths, 0 to 16. Zero is the patch's own
   * Hold time. Only heard while the patch's Length is Hold.
   */
  hold: number;
  /** How hard it plays, 0 to 127; 127 is full. */
  velocity: number;
  /** Its timing in ms, −50 to 50: negative is early, positive late. */
  nudge: number;
}

/**
 * A track, of one of two kinds (epic 28). A melody track plays one patch on
 * its own voice, monophonic: a new step cuts the last. A drums track
 * (`drums` set) plays a synthesised kit and no patch. Each kind is named by
 * its place among its own kind: "Track 2", "Drums 1" (`trackName`).
 */
export interface Track {
  /** The pattern's length in sixteenths: 4, 8, or whole bars up to 256. */
  length: number;
  /** The step of the pattern that `steps` and the lanes' `hits` begin at, on a page of 64. */
  first: number;
  /** Its fader in the mix, 0 to 2. */
  gain: number;
  /** The patch it plays, by id; null on a drums track. Read only: a pick goes through `setTrackPatch`. */
  patch: number | null;
  /** Its own name ("Sub bass"); empty shows its place. Read only: a rename goes through `renameTrack`. */
  label: string;
  /**
   * The pattern these steps and hits are, by id; null on a track with none. Sent back with them,
   * so steps of a pattern no longer shown are dropped.
   */
  pattern: number | null;
  /** Sixty-four steps from `first`. Those past `length` are kept, not played. Blank on a drums track. */
  steps: Step[];
  /** A drums track's kit; null on a melody track. */
  drums: Kit | null;
  /** Its sidechain: which track ducks it, and Key only. */
  duck: Duck;
}

/** Release's range in ms. `shard_dsp::duck` in Rust. */
export const DUCK_RELEASE_MIN = 10;
export const DUCK_RELEASE_MAX = 1000;

/**
 * A track's sidechain (roadmap row 41). Each step of the key track dips this
 * track's volume, the step's velocity scaling the depth; a drums track keys
 * by its first kick lane. A muted key does not pump, nor one silenced by a solo, unless
 * it is Key only.
 */
export interface Duck {
  /** The place of the track that ducks it. Read only: a pick goes through `setTrackDuck`. */
  by: number | null;
  /** How far a full-velocity step dips the volume, 0 to 1 (silence). */
  depth: number;
  /** How long the dip takes to come back, in ms. */
  release: number;
  /** Silent, its steps still keying whatever it ducks. */
  key_only: boolean;
}

/**
 * The level above the patch: the arrangement's tempo and swing, and its
 * tracks in one order: up to eight melody tracks, each playing its own
 * patch, and up to four drums tracks.
 */
export interface Tracker {
  tempo: number;
  /** Of a sixteenth, 0 to 0.75, on the even steps. */
  swing: number;
  tracks: Track[];
}

/** A track's name as Shard shows it: its own name, else its place ("Track 2", "Drums 1"). */
export function trackName(tracks: Track[], i: number): string {
  const label = tracks[i]?.label?.trim();
  if (label) return label;
  return trackPlace(tracks, i);
}

/** A track's place among its own kind: "Track 2", "Drums 1". */
export function trackPlace(tracks: Track[], i: number): string {
  const drums = tracks[i]?.drums != null;
  const nth = tracks.slice(0, i + 1).filter((t) => (t.drums != null) === drums).length;
  return `${drums ? 'Drums' : 'Track'} ${Math.max(1, nth)}`;
}

/** Tune's reach in semitones either way, and Decay's range. `kit.rs` in Rust. */
export const KIT_TUNE_RANGE = 12;
export const KIT_DECAY_MIN = 0.25;
export const KIT_DECAY_MAX = 4;

/**
 * One lane of a drums track's kit (epic 49): its name, the synthesised drum
 * it plays, and its hits, a velocity a step, 0 to 127, zero for no hit, so
 * several lanes land on one step. Only the hits are written back.
 */
export interface KitLane {
  label: string;
  /** `kick`, `snare`, `hat` or `material`. */
  kind: string;
  hits: number[];
  /** The material a `material` lane plays, by id, or null. Read only. */
  material: number | null;
}

/** A drums track's kit: its lanes, in the grid's order. Its length and fader are the track's. */
export interface Kit {
  lanes: KitLane[];
  /** Whether it plays. */
  on: boolean;
  /** Semitones, every drum together. */
  tune: number;
  /** A factor on every drum's decay; 1 is as designed. */
  decay: number;
}

export const getTracker = () => invoke<Tracker>('tracker');
/**
 * Takes the tempo, swing and each track's steps or grid, length, fader and
 * kit, by place; never adds, removes or re-patches a track. Answers with it clamped
 * and snapped, as the engine plays it.
 */
export const setTracker = (tracker: Tracker) => invoke<Tracker>('set_tracker', { tracker });

/**
 * A whole-pattern edit on one track (`tracker::Edit` in Rust): clear,
 * paste or repeat a bar, rotate the steps, transpose. One step of Undo.
 * Answers with the tracker as it now is.
 */
export type TrackerEdit =
  | { op: 'clear_bar'; bar: number }
  | { op: 'paste_bar'; bar: number; steps: Step[] }
  | { op: 'repeat_bar'; from: number }
  | { op: 'duplicate' }
  | { op: 'rotate'; by: number }
  | { op: 'transpose'; semis: number; bar: number | null };
export const editTracker = (track: number, edit: TrackerEdit) =>
  invoke<Tracker>('edit_tracker', { track, edit });

/** The most melody tracks a session plays at once: the engine's voices. */
export const MAX_MELODY_TRACKS = 8;
/** The most drums tracks: the engine's kits. */
export const MAX_DRUMS_TRACKS = 4;
/** Lanes in a kit. `MAX_LANES` in Rust. */
export const MAX_LANES = 8;

/** A MIDI device as Settings → Controllers lists it. */
export interface DeviceView {
  /** The port name CoreMIDI gives it. Identity; the name is yours to edit. */
  port: string;
  name: string;
  connected: boolean;
  /** The profile's name when shard drives this device, else null. */
  surface: string | null;
}

/** One knob or pad, learned the first time it was touched. */
export interface ControlView {
  id: number;
  device: string;
  channel: number;
  kind: 'cc' | 'note';
  number: number;
  role: 'knob' | 'pad';
  /** 'absolute' for a pot, or the encoding for an endless encoder. */
  mode: string;
  /** What this channel is called: 'Ch 5', or the name you gave it. */
  bank: string;
  name: string;
  /** Moved within the last quarter second. */
  active: boolean;
  /** The last value it sent, 0 to 127. */
  last: number | null;
  /**
   * For an endless encoder, what that last value decoded to. The turn-left
   * test: one click anticlockwise reads −1 under the right encoding.
   */
  delta: number | null;
}

export interface ControllersView {
  devices: DeviceView[];
  controls: ControlView[];
  roles: string[];
  modes: string[];
  /** The control being calibrated, and what to tell the person to do. */
  calibrating: number | null;
  instruction: string | null;
  /** What calibration last worked out, in plain words. */
  found: { seq: number; text: string } | null;
  /** What went wrong with `controllers.json` at startup, if anything. */
  trouble: string | null;
}

export const controllers = () => invoke<ControllersView>('controllers');
export const renameControl = (id: number, name: string) =>
  invoke<ControllersView>('rename_control', { id, name });
export const setControlRole = (id: number, role: string) =>
  invoke<ControllersView>('set_control_role', { id, role });
export const setControlMode = (id: number, mode: string) =>
  invoke<ControllersView>('set_control_mode', { id, mode });
export const calibrateControl = (id: number) =>
  invoke<ControllersView>('calibrate_control', { id });
export const cancelCalibrate = () => invoke<ControllersView>('cancel_calibrate');
export const renameBank = (port: string, channel: number, name: string) =>
  invoke<ControllersView>('rename_bank', { port, channel, name });
export const forgetControl = (id: number) => invoke<ControllersView>('forget_control', { id });
export const renameDevice = (port: string, name: string) =>
  invoke<ControllersView>('rename_device', { port, name });
export const forgetDevice = (port: string) => invoke<ControllersView>('forget_device', { port });

/** One mapped parameter, as its row draws it. */
export interface MappingView {
  control: number;
  control_name: string;
  /** Waiting for the knob to pass through the value. */
  armed: boolean;
  /** Where the knob physically is, 0 to 1, once it has said. */
  knob: number | null;
}

export interface MapInfo {
  id: number;
  name: string;
}

/** A knob a row can pick from its menu. */
export interface KnobInfo {
  id: number;
  name: string;
  device: string;
  /** The channel's name. Device plus bank is the namespace the menu groups by. */
  bank: string;
  /** An endless encoder, which never arms and draws no ghost mark. */
  relative: boolean;
}

export interface LearnReport {
  seq: number;
  ok: boolean;
  text: string;
}

/** The active controller map, polled beside the parameters. */
export interface MappingsView {
  active: MapInfo | null;
  maps: MapInfo[];
  /** Every knob known, so a row can choose one rather than learn it. */
  knobs: KnobInfo[];
  /** By parameter id. */
  mappings: Record<string, MappingView>;
  /** The parameter waiting for a control to move. */
  learning: string | null;
  report: LearnReport | null;
}

export const EMPTY_MAPPINGS: MappingsView = {
  active: null,
  maps: [],
  knobs: [],
  mappings: {},
  learning: null,
  report: null,
};

export const mappings = () => invoke<MappingsView>('mappings');
export const learnMidi = (id: string) => invoke<void>('learn_midi', { id });
export const mapMidi = (id: string, control: number) => invoke<void>('map_midi', { id, control });
export const cancelLearn = () => invoke<void>('cancel_learn');
export const forgetMidi = (id: string) => invoke<void>('forget_midi', { id });
export const setActiveMap = (id: number) => invoke<MappingsView>('set_active_map', { id });
export const addMap = (name: string) => invoke<MappingsView>('add_map', { name });
export const renameMap = (id: number, name: string) =>
  invoke<MappingsView>('rename_map', { id, name });

// The timeline (epic 64). Times are ticks: 960 to a quarter.

export interface TimelinePattern {
  id: number;
  /** "A", "B", or its own name. */
  label: string;
  length: number;
  /** Changes with its notes. Zero on a track that draws none. */
  rev: number;
}

export interface TimelineClip {
  id: number;
  pattern: number | null;
  start: number;
  length: number;
  /** How far into the pattern the clip begins. */
  offset: number;
}

export interface TimelineTrack {
  /** Whether its clips draw their notes, rather than only a name. */
  preview: boolean;
  patterns: TimelinePattern[];
  clips: TimelineClip[];
}

export interface Timeline {
  loop_start: number;
  loop_end: number;
  /** The selected clip's id. */
  selected: number | null;
  /** In the tracks' order, as `Tracker.tracks` has them. */
  tracks: TimelineTrack[];
}

export const getTimeline = () => invoke<Timeline>('timeline');
/** What a pattern's clips draw (`PatternNotes` in `clips.rs`). */
export interface PatternNotes {
  drums: boolean;
  /** The kit's lanes; zero on a melody track. */
  lanes: number;
  /** In ticks. */
  length: number;
  /** Start, length, pitch and lane. A length of zero is the patch's own Hold. */
  notes: [number, number, number, number][];
}
export const patternNotes = (id: number) => invoke<PatternNotes>('pattern_notes', { id });
/** A melody pattern as the roll draws it (`RollNotes` in `clips.rs`). */
export interface RollNotes {
  /** In ticks. */
  length: number;
  notes: RollNote[];
}
export interface RollNote {
  id: number;
  start: number;
  /** Zero is the patch's own Hold. */
  length: number;
  pitch: number;
  velocity: number;
}
export const rollNotes = (id: number) => invoke<RollNotes>('roll_notes', { id });

/** One edit to one note (`NoteEdit` in `notes.rs`). `free` leaves it off the grid. */
export type NoteEdit =
  | { op: 'add'; start: number; length: number; pitch: number; free?: boolean }
  | { op: 'move'; note: number; start: number; pitch: number; free?: boolean }
  | { op: 'resize'; note: number; length: number; free?: boolean }
  | { op: 'delete'; note: number };

/** One step of Undo. Answers the id of the note added, moved or stretched. */
export const editNotes = (pattern: number, edit: NoteEdit) =>
  invoke<number | null>('edit_notes', { pattern, edit });

/** Label or Preview for a track's clips: saved with the session, and no edit. */
export const setTrackPreview = (track: number, on: boolean) =>
  invoke<Timeline>('set_track_preview', { track, on });
/** Selects a clip and its track, or none. Clip ids change when undo brings a clip back. */
export const selectClip = (id: number | null) => invoke<Timeline>('select_clip', { id });

/** One edit to the clips or the loop region (`clips.rs`): ticks, tracks by place. */
export type ClipEdit =
  | { op: 'add'; track: number; start: number; length: number }
  | { op: 'move'; clip: number; track: number; start: number }
  | { op: 'resize'; clip: number; start: number; length: number }
  | { op: 'duplicate'; clip: number; track?: number; start?: number }
  | { op: 'make_unique'; clip: number }
  | { op: 'delete'; clip: number }
  | { op: 'change_pattern'; clip: number; pattern?: number }
  | { op: 'rename'; pattern: number; label: string }
  | { op: 'set_loop'; start: number; end: number };

/** One step of Undo, and none when nothing changes. Answers the timeline as it now is. */
export const editClips = (edit: ClipEdit) => invoke<Timeline>('edit_clips', { edit });
/** Shows the page of the selected clip's pattern that holds step `first`. */
export const showPage = (first: number) => invoke<Tracker>('show_page', { first });
/** Moves the playhead to the bar `tick` is in: at the next bar line while playing. */
export const seek = (tick: number) => invoke<void>('seek', { tick });

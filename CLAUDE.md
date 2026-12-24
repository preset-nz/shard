# CLAUDE.md — shard

Sample-shaping instrument. Granular playback plus destructive shaping.

## Read this first

**Planning lives at `~/rhizomatic-preset/guidance/projects/shard/`, not here.**
Read its `README.md` and `open-questions.md` before proposing work.

**Those documents are leans, not law.** This is a greenfield project that is
evolving, and it was explicitly asked that a later session not argue from an
earlier session's decisions as if they were settled. If contact with the code
contradicts a guidance doc, the code wins and the doc gets updated. Say so
rather than working around it.

## Architecture

Three crates, and the boundary around the first is the important part.

- `crates/shard-dsp` — the engine. **No audio device, no file I/O, no UI, no
  async, and one dependency: `preset-math`** (Georg, 2026-10-05), for the
  modulation envelopes' curves. It has none of its own and its `evaluate`
  never allocates; curves are built on the command thread and cross in the
  modulation swap. If anything else here needs a crate, it probably belongs in
  the layer above. Everything is `cargo test`able with no sound
  card.
- `crates/shard-play` — a CLI that makes the engine audible. Owns cpal, hound
  and argument parsing.
- `crates/shard-probe` — a MIDI probe, and not part of the app. `just probe`
  lists ports, `just probe "listen 30"` prints what a controller sends, and
  `just probe "send <port> B0,2C,05"` sends raw hex back. Every controller so
  far has needed measuring and every assumption made without it has been
  wrong, so this is kept rather than rewritten each time. The LPD8 table and
  the whole Launch Control 3 protocol were measured with it.

The app is a Tauri and React shell (`src-tauri/`, `src/`) on ux-kit,
app-kit and rhizome, like the rest of the family. Audio stays in the Rust
process; the webview never sees a sample. That rule forbids DSP in
JavaScript, not a web UI.

## Audio thread rules

All of `shard-dsp` ends up on the audio thread. Non-negotiable:

- No allocation, no locks, no logging in anything called per sample.
- Every buffer is sized once, at construction.
- Parameters cross in through the atomic `ParamBank`, read once per block.
- Anything that allocates (loading a sample) happens above, before the stream
  starts or across a queue.

The first rule is enforced. `shard_dsp::rt::GuardedAlloc` counts allocator
calls (frees included) inside the audio callback in debug builds, and the app
shows the count beside its meters. `crates/shard-dsp/tests/audio_thread.rs`
holds it at zero. **When you add something the callback calls, add it to that
test.** Two traps it has already caught: a buffer dropped on the audio thread
(hand it back instead), and a mutex's first lock, which allocates on macOS
(lock every hand-off slot once before the stream starts).

## Parameters

`params.rs` holds one flat table. **Ids are a wire format** — renaming one
breaks every saved patch. Each entry declares its own smoothing time, and the
taper is both a value mapping and a hint about what control to draw.

Keep the table small: no parameter the DSP does not read. It is never a reason to limit what a node does (Georg, 2026-09-27, on FM operator count: "wouldn't we make the things that make good things?").

**The session is a rhizome document, and the tree is the source of truth**
(epic 32). `src-tauri/src/object_model/` declares Shard's node types and
compiles the tree into what the engine reads (`compile.rs`, the `Plan`);
`src-tauri/src/session.rs` holds the document and hands the engine only what
changed after every edit, undo, redo and open. **Every write goes through the
session.** Nothing writes `bank` or `arrangement` directly except the played
rows (`arrangement.tape.brake`, `arrangement.tape.reverse`, which slow every
track): a direct write is reverted, silently, by
the next edit. **Several tracks, one voice or kit each** (epic 28): the
arrangement's one order `tracks` holds melody tracks (`track` nodes) and
drums tracks (`drums` nodes, story d). The *k*-th melody track plays its own
patch on engine voice *k*, through its own feed (`session::VoiceFeed`: bank,
steps, readings, fader, switch and swap slots); the *k*-th drums track plays
engine kit *k* through `session::KitFeed`. A drums track's lanes (epic 49)
are `lane` nodes in its order `lanes`, the grid's; a new drums track is written with four.
**Notes are what a track holds** (epic 63, format 2): each track has one
`pattern` child, and each step or hit is a `note` in it (a hit names its lane
by `note.lane`). The webview and the engine's step words still see `steps` and
each lane's `hits`, read out of the notes by `object_model::notes` and written
back touching only the notes that changed, so a note off the grid survives an
edit beside it. A file below `arrangement.format` 2 is upgraded as text before
rhizome reads it (`upgrade.rs`); never read a `.shard` any other way. Each lane node
holds one kit slot for its life (`Sent::kit_slots`), so the grid's order
never reaches the engine. Map a track's place to its voice
or kit only through `tracker::Slot` (`Tracker::slots`), never by index. The **current patch** (epic 10) is the session's, not the
document's: every patch-scoped command acts on it (`patch_node(tree,
current)`, `locate`) and the patch view shows it, but it never decides what
plays. A selected patch no track plays loops on the last voice
(`session::AUDITION`). Undo is rhizome's, one step per gesture.
**Mute and solo are the one exception to the tree** (epic 28, story c): they
are session state by track node (`Sent::mix`), never an edit, so a press is
no undo step and no unsaved mark. `Session::save` writes them into a copy of
the tree (`with_mix`) and saves that; `open` reads them back. Never write
`track.mute`, `track.solo` (or a drums track's `drums.mute`, `drums.solo`,
`om::mix_keys`) into the live tree. The engine lands a press on
the next bar (`shard_dsp::mix`; mute wins over solo).
**Sidechain** (row 41, `shard_dsp::duck`): a track's *Ducked by* is a
reference to the key track's node (`om::duck_keys`), never a place; set it
only through `Session::set_track_duck`, and Remove Track clears the
references to the removed track in the same step. Depth, Release and Key
only are tree values like the fader, and unlike mute. The key's steps dip
the volume, velocity scaling depth; a drums key keys by its first kick lane. A key
pumps while heard, or while Key only and not muted: a muted key, or one
silenced by another's solo, does not. The engine finds every channel's step
onsets for a frame before mixing any channel, so a dip starts on its key's
sample; at rest the dip is exactly 1.0, keep it so.

**Global LFOs** (roadmap row 43) are `lfo` nodes in their own category,
`/globals`, listed in its order `modulators`: beside the patches, not in one.
Any patch's row may link one, and any track's effect (`links_hold`); the
arrangement's rows follow nothing yet, and there is no global envelope. The engine holds one `Globals`
set, advanced once a block and handed over through `Voices::globals_swap`;
each voice's `ModSet` reads it by id (`Source::Global`, `ModSet::follow`),
unsalted, so every patch on a global moves with it. A file saved before
globals opens unchanged: rhizome makes a category a file lacks.

**The table is the patch, and the tracker is the level above it.** Tempo,
swing and tracks of steps belong to the arrangement, not to a sound, so they are not
parameters: they live in the arrangement node of the session (the `Tracker`
type in `src-tauri/src/tracker.rs` is how they cross to the webview and the
engine), and reach the engine through a `steps::StepBank` per voice and one
for the transport (`Engine::set_voice_steps`, `Engine::set_transport`), once
a block. A track's fader is `track.gain` on its node, not a row
(`Engine::set_voice_gain`). A value that should survive loading a
different patch does not belong in `params.rs`.

**The arrangement has its own table.** Its chain over the tracks (its own
palette, the filter and the output) and the limiter live in
`shard_dsp::arrangement`, ids under `arrangement.`. Its effect rows are
borrowed from `params.rs` so the two cannot drift. It reaches the engine
through `Engine::set_arrangement`, once a block, and the patch preview hears
the patch without it.

**A track's own effects** (epic 65) are `insert-<kind>` nodes in the order
`chain` of a `track` or `drums` node, made by the palette's loop, so a new
kind gets both names. The second name is what older Shards need: they keep an
unknown `insert-reverb`, and refuse every edit for a `reverb` under a track.
Their rows are `track.fx.…`, the selected track's (`object_model::home`), and
`Plan::track_values` holds each track's. They have no page, menu entry or
presets of their own. The session hands each channel its track's chain
(`Session::hand_strips`, `lib.rs::hand_strip`), in alone mode none.
They follow global LFOs only: a strip has its own `ModSet`, tagged with the
channel's `placed` count so a track's links never land on another track.
Name a link by the track's node, since `track.` ids are the same on every track.
In the window they are on the selected track's card in the inspector
(`TrackEffects.tsx`); `chainLevel.ts` says which chain the Effect menu and
Backspace act on.

**Every switchable node follows one pattern, by role.**
- Its switch is `<node>.on`, drawn in the section header.
- A **generator** makes sound, and its first row after the switch is
  `<node>.gain`, named "Gain". It is listed in `GENERATORS`; today that is the
  plain sample (`material`), the cloud (`grain`), two-operator FM (`fm`),
  noise (`noise`) and dust (`dust`). Generators are summed.
- An **effect** shapes sound, and its first row is `<node>.mix`, named "Mix", defaulting to 0: an added effect is silent until
  its Mix is raised (Georg, 2026-10-10).
- `amp.gain` is the master gain, after everything.
- No row's name repeats its node's name, because the header already says it.
- The panel draws rows in table order, so order in `params.rs` is layout.

**The process lane is a palette** (`guidance/projects/shard/design/effect-palette.md`).
Drive, crush, ring, chorus, overtone, flanger, wear, delay, echo, rise and
reverb are *kinds* (`shard_dsp::fx::Kind`). A chain owns a fixed pool of two
instances of each, and a chain starts empty: you add the effects you want and
put them in any order. An instance's rows are `fx.<n>.<kind>.<param>`; the
order is sixteen stepped rows, `fx.order.0` to `fx.order.15`. The same holds in
the arrangement, under `arrangement.`.
- **Instance numbers are a wire format.** `fx::POOL` is append-only, and a test
  pins its start. The kind's rows are templates in `fx_rows.rs`, written with
  the kind's own ids (`chorus.mix`); `fx.rs` turns them into instance rows.
- The order is read raw, never through an LFO, and no controller or link may
  target it. Reordering ducks the chain for 5 ms; adding resets the instance
  and fades it in; removing fades it out and deletes the effect's node (undo
  brings it back with its settings).
- In the session an effect is a node in its chain; the k-th of a kind plays
  copy k, so the same tree always compiles to the same ids.
- An empty chain is a bit-exact passthrough. An effect not in the chain costs
  nothing.
- Filter, ladder, envelope, tape and output are a patch's sections, not
  palette items: one each at most, never removed. **No section is
  predefined** (Georg, 2026-10-14): a new patch holds only its material, and
  a write to a row of a section the patch lacks makes it in the same undo
  step (`object_model::home`, `ShardEdit::section`). An absent section reads
  as its defaults, so a new kind needs no edit to any saved file.
- **A generator is in the patch while its node is.** Add makes the node,
  switched on; Remove deletes it (undo brings it back with its settings); its
  switch only mutes it. An absent generator is off whatever its switch's
  default. The webview learns which there are from Rust (`generators`), never
  from `<g>.on`.
- To add a kind: `guidance/projects/shard/docs/adding-an-effect.md`.

The tests `every_switchable_node_leads_with_its_level` and
`no_parameter_repeats_its_node_name` hold this, so a node that breaks the
pattern fails `just check`.

## Testing

Prefer tests that assert a contract rather than a value: windows reach silence
at both ends, a parameter sweep produces no discontinuity, density does not
double as a volume control, output never leaves the valid range. Those catch
real regressions; a golden sample buffer does not.

## Conventions

- `just check` before committing: fmt, clippy with `-D warnings`, tests,
  licence gate.
- Licensing is permissive-only, no copyleft in the tree. `just licences`
  enforces it. Symphonia is excluded deliberately, being MPL-2.0.
- Family rules are in `../../CLAUDE.md`.

//! A track's notes as the engine plays them: a schedule of events in ticks,
//! and a cursor that walks it against the shared transport (epic 63).
//!
//! A tick is a 240th of a sixteenth, so a quarter note is 960. A note starts
//! at a tick counted from the beginning of its schedule and lasts a number of
//! ticks, on or off the grid. A schedule can be as long as a song (epic 64),
//! so the cursor never counts samples from the start: it compares whole
//! steps as integers, and samples only within reach of the event's own step.
//! The schedule is compiled on the command thread
//! and swapped in; nothing here allocates once it is built, and the
//! `refill_*` calls reuse the capacity they were made with.
//!
//! The cursor replaces `StepClock` and `KitClock`. On the grid it fires on
//! the same sample a step's onset always was, so a pattern of plain steps
//! renders bit for bit as it did.

use crate::kit::{KitPattern, MAX_LANES};
use crate::steps::{Beat, StepParams, HOLD_MAX, PITCH_RANGE, STEPS};

/// Ticks in a sixteenth.
pub const TICKS_PER_STEP: u32 = 240;
/// Ticks in a quarter note.
pub const PPQN: u32 = 960;
/// How far from a step a note can start and still belong to it: a fifth of a
/// step, the nudge limit (`steps::NUDGE_REACH`). Inside it, a note on an odd
/// step is swung with that step.
pub const REACH: u32 = 48;
/// The most events one schedule holds: a melody of straight sixteenths for
/// 4,096 bars, or a full eight-lane drums grid for 512. A session that needs
/// more is refused where it is built, not allocated for on the audio thread.
pub const MAX_EVENTS: usize = 65_536;

/// One note, or one drum hit, placed in its schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Event {
    /// Where it starts, in ticks from the schedule's beginning.
    pub tick: u32,
    /// How long it is held, in ticks. Zero is the patch's own Hold time, or
    /// on a hit, play out.
    pub length: u32,
    /// Semitones, held to `PITCH_RANGE` either way. Ignored on a hit.
    pub pitch: i8,
    /// 0 to 127.
    pub velocity: u8,
    /// The kit slot of a hit. Ignored on a melody track.
    pub lane: u8,
    /// Set when `tick` is in reach of an odd sixteenth, so swing delays it.
    pub swung: bool,
}

/// Whether a note starting at `tick` is swung: it lies within `REACH` of an
/// odd sixteenth.
#[inline]
pub fn swung_at(tick: u32) -> bool {
    let nearest = (tick + TICKS_PER_STEP / 2) / TICKS_PER_STEP;
    nearest % 2 == 1 && tick.abs_diff(nearest * TICKS_PER_STEP) <= REACH
}

/// Ticks in a millisecond at `tempo_bpm`.
#[inline]
fn ticks_per_ms(tempo_bpm: f32) -> f32 {
    tempo_bpm.clamp(20.0, 300.0) * (PPQN as f32 / 60_000.0)
}

/// A step's nudge, in milliseconds, as ticks at the tempo, held to `REACH`.
/// The one conversion the schedule, the file's upgrade and the steps view
/// share, so they can't drift apart.
pub fn nudge_ticks(ms: i8, tempo_bpm: f32) -> i32 {
    let ms = ms.clamp(-crate::steps::NUDGE_MAX_MS, crate::steps::NUDGE_MAX_MS);
    (f32::from(ms) * ticks_per_ms(tempo_bpm))
        .round()
        .clamp(-(REACH as f32), REACH as f32) as i32
}

/// A note's distance from its step, in ticks, as the milliseconds a nudge
/// shows at the tempo: `nudge_ticks`' inverse, held to the nudge limit.
pub fn ticks_nudge(ticks: i32, tempo_bpm: f32) -> i8 {
    let max = f32::from(crate::steps::NUDGE_MAX_MS);
    (ticks as f32 / ticks_per_ms(tempo_bpm))
        .round()
        .clamp(-max, max) as i8
}

/// A pattern's or a song's events, sorted by tick, and its length in ticks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Schedule {
    pub events: Vec<Event>,
    /// The length of the loop in ticks. Events at or past it are kept but never
    /// played.
    pub length: u32,
}

impl Schedule {
    /// Nothing, with room for `capacity` events so `refill_*` never allocates.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            events: Vec::with_capacity(capacity.min(MAX_EVENTS)),
            length: 16 * TICKS_PER_STEP,
        }
    }

    /// A melody track's steps as notes: each step that is on becomes one
    /// event at its step's tick plus its nudge, held to `REACH` and, on the
    /// first step, to zero.
    pub fn from_steps(p: &StepParams) -> Self {
        let mut s = Self::with_capacity(STEPS);
        s.refill_from_steps(p);
        s
    }

    /// A drums track's hits as events, one per lane per step.
    pub fn from_kit(p: &KitPattern) -> Self {
        let mut s = Self::with_capacity(STEPS * MAX_LANES);
        s.refill_from_kit(p);
        s
    }

    /// A pattern's notes as a schedule, `length` ticks long: what the
    /// session builds from a track's notes on the command thread. A pattern
    /// holds at most four bars, so a longer `length` is cut to that.
    pub fn from_notes(length: u32, notes: impl IntoIterator<Item = Event>) -> Self {
        Self::from_events(notes, length.min(STEPS as u32 * TICKS_PER_STEP))
    }

    /// Events as a schedule of any length, `length` ticks long (at least a
    /// step). Built on the command thread.
    ///
    /// Events are sorted by tick, and by lane within a tick, so a drums
    /// track's hits come in the order a step's lanes always did. One at or
    /// past `length` is left out (it is kept in the file, not played), pitch
    /// and velocity are held in range, and `swung` is set from the tick. At
    /// most `MAX_EVENTS` are kept; the host reports a track with more.
    pub fn from_events(events: impl IntoIterator<Item = Event>, length: u32) -> Self {
        let length = length.max(TICKS_PER_STEP);
        let mut events: Vec<Event> = events
            .into_iter()
            .filter(|e| e.tick < length)
            .map(|e| Event {
                pitch: e.pitch.clamp(-PITCH_RANGE, PITCH_RANGE),
                velocity: e.velocity.min(crate::steps::VELOCITY_MAX),
                swung: swung_at(e.tick),
                ..e
            })
            .collect();
        events.sort_by_key(|e| (e.tick, e.lane));
        events.truncate(MAX_EVENTS);
        Self { events, length }
    }

    /// The first event at or after step `step`: where a cursor lands. One
    /// before it, however close, belongs to the bar before.
    pub fn first_from(&self, step: u64) -> usize {
        let at = step * u64::from(TICKS_PER_STEP);
        self.events.partition_point(|e| u64::from(e.tick) < at)
    }

    /// What is left of a note still held at step `step`, as a note starting
    /// there: for a melody track that lands in the middle of one. Nothing
    /// when a note starts on that step, or when the last note before it is
    /// over or has no length of its own. A track plays one note at a time, so
    /// an earlier, longer one was cut by the last. Not for drum hits.
    pub fn held(&self, step: u64) -> Option<Event> {
        let at = step * u64::from(TICKS_PER_STEP);
        let next = self.first_from(step);
        if self
            .events
            .get(next)
            .is_some_and(|e| u64::from(e.tick) <= at + u64::from(REACH))
        {
            return None;
        }
        let e = *self.events[..next].last()?;
        let end = u64::from(e.tick) + u64::from(e.length);
        (e.length > 0 && end > at).then(|| Event {
            tick: at as u32,
            length: (end - at) as u32,
            swung: false,
            ..e
        })
    }

    /// `from_steps` into this schedule's own capacity, with no allocation.
    /// Events past the capacity are dropped.
    pub fn refill_from_steps(&mut self, p: &StepParams) {
        let length = p.length.clamp(1, STEPS as u32);
        self.events.clear();
        self.length = length * TICKS_PER_STEP;
        for k in 0..length {
            if (p.pattern >> k) & 1 == 0 || self.events.len() == self.events.capacity() {
                continue;
            }
            let i = k as usize;
            let nudge = nudge_ticks(p.nudges[i], p.tempo_bpm);
            let nudge = if k == 0 { nudge.max(0) } else { nudge };
            let tick = (k * TICKS_PER_STEP) as i32 + nudge;
            let tick = tick as u32;
            self.events.push(Event {
                tick,
                length: u32::from(p.holds[i].min(HOLD_MAX)) * TICKS_PER_STEP,
                pitch: p.pitches[i].clamp(-PITCH_RANGE, PITCH_RANGE),
                velocity: p.velocities[i].min(crate::steps::VELOCITY_MAX),
                lane: 0,
                swung: swung_at(tick),
            });
        }
    }

    /// `from_kit` into this schedule's own capacity, with no allocation.
    pub fn refill_from_kit(&mut self, p: &KitPattern) {
        let length = p.length.clamp(1, STEPS as u32);
        self.events.clear();
        self.length = length * TICKS_PER_STEP;
        for k in 0..length {
            for (v, row) in p.hits.iter().enumerate() {
                let hit = row[k as usize];
                if hit == 0 || self.events.len() == self.events.capacity() {
                    continue;
                }
                let tick = k * TICKS_PER_STEP;
                self.events.push(Event {
                    tick,
                    length: 0,
                    pitch: 0,
                    velocity: hit.min(crate::kit::HIT_MAX),
                    lane: v as u8,
                    swung: swung_at(tick),
                });
            }
        }
    }
}

/// Walks a schedule against the transport, a frame at a time.
///
/// Events fire in the schedule's order: one whose onset has been reached
/// waits for every event before it, so a note after a swung one never sounds
/// ahead of it.
#[derive(Debug, Clone, Default)]
pub struct Cursor {
    /// The next event to fire in this pass.
    next: usize,
    /// Which pass of the loop the last frame was in.
    pass: Option<u64>,
    /// The step the last frame was in, for the playhead.
    step: Option<u32>,
    running: bool,
    /// Started while the transport was already past its first frame: what has
    /// begun without this track is skipped, so it waits for its next note.
    joining: bool,
}

impl Cursor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start or stop. Starting forgets the place, and joins a transport that
    /// may already be running.
    pub fn set_running(&mut self, running: bool) {
        if running && !self.running {
            self.next = 0;
            self.pass = None;
            self.step = None;
            self.joining = true;
        }
        self.running = running;
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// The step the cursor is in, for the UI's playhead. None while stopped.
    pub fn current(&self) -> Option<u32> {
        if self.running {
            self.step
        } else {
            None
        }
    }

    /// Where an event begins, in samples after the start of its own step
    /// (`e.tick / TICKS_PER_STEP`): past a whole step when a note just
    /// before an odd step is swung with it.
    ///
    /// Rounded as a sum of `f32`s from the start of its four bars, which is
    /// what an onset in a pattern always was, so a note keeps its sample. The
    /// rounding never grows with the place in the song.
    #[inline]
    fn late(e: &Event, len: f32, swing: f32) -> f64 {
        let base = ((e.tick / TICKS_PER_STEP) % STEPS as u32) as f32 * len;
        let part = ((e.tick % TICKS_PER_STEP) as f32 / TICKS_PER_STEP as f32) * len;
        let late = if e.swung { swing * len } else { 0.0 };
        f64::from(base + part + late) - f64::from(base)
    }

    /// Whether the event's onset is at or before `offset` samples into step
    /// `step` of the loop. `offset` may be negative, or more than a step.
    #[inline]
    fn reached(e: &Event, step: u64, offset: f64, len: f32, swing: f32) -> bool {
        let steps = step as i64 - i64::from(e.tick / TICKS_PER_STEP);
        steps as f64 * f64::from(len) + offset >= Self::late(e, len, swing)
    }

    /// The first event not reached at `offset` samples into `step`, found
    /// without walking the song: every event two or more steps back has been
    /// reached, since none starts a step and a half after its own.
    fn place(s: &Schedule, step: u64, offset: f64, len: f32, swing: f32) -> usize {
        let from = s
            .events
            .partition_point(|e| u64::from(e.tick / TICKS_PER_STEP) + 2 <= step);
        from + s.events[from..]
            .iter()
            .position(|e| !Self::reached(e, step, offset, len, swing))
            .unwrap_or(s.events.len() - from)
    }

    /// Skip to the first event not yet reached at `beat`: for after a new
    /// schedule has been swapped in, or a track joining mid-play.
    pub fn seek(&mut self, s: &Schedule, beat: &Beat, swing: f32) {
        let swing = swing.clamp(0.0, 0.5);
        let steps = u64::from((s.length / TICKS_PER_STEP).max(1));
        self.next = Self::place(s, beat.step % steps, beat.offset, beat.len, swing);
    }

    /// Find the place in a schedule that has just been swapped in or refilled
    /// while the cursor runs: the events not yet reached (this frame's among
    /// them) are still to come, and the pass carries on, so a changed length
    /// doesn't replay the loop's start. Does nothing before the first frame,
    /// where `tick` places the cursor itself.
    pub fn resync(&mut self, s: &Schedule, beat: &Beat, swing: f32) {
        // On a frame the transport landed on, `tick` lands in the new
        // schedule; the frame before was somewhere else.
        if !self.running || self.joining || beat.landed {
            return;
        }
        let swing = swing.clamp(0.0, 0.5);
        let steps = u64::from((s.length / TICKS_PER_STEP).max(1));
        self.pass = Some(beat.step / steps);
        // The last frame was a sample back: what it reached has already fired.
        self.next = Self::place(s, beat.step % steps, beat.offset - 1.0, beat.len, swing);
    }

    /// This frame, at `beat` on the transport, which swings by `swing`. Calls
    /// `fire` for each event whose onset the frame reaches. Allocates nothing.
    #[inline]
    pub fn tick(&mut self, s: &Schedule, beat: &Beat, swing: f32, mut fire: impl FnMut(&Event)) {
        if !self.running {
            return;
        }
        let swing = swing.clamp(0.0, 0.5);
        let steps = u64::from((s.length / TICKS_PER_STEP).max(1));
        let step = beat.step % steps;
        let pass = beat.step / steps;
        // Past the song's end nothing fires, and the place is found again if
        // the song goes on.
        if beat.over {
            self.joining = true;
            self.step = None;
            return;
        }
        let joining = core::mem::take(&mut self.joining);
        if beat.landed {
            // The start or a jump: everything from this step on is to come,
            // whatever pass it was in and whether it has moved on or back.
            self.next = s.first_from(step);
        } else if joining && (beat.step != 0 || beat.offset != 0.0) {
            self.seek(s, beat, swing);
        } else if self.pass != Some(pass) {
            self.next = 0;
        }
        self.pass = Some(pass);
        self.step = Some(step as u32);
        while let Some(e) = s.events.get(self.next) {
            if e.tick >= s.length || !Self::reached(e, step, beat.offset, beat.len, swing) {
                break;
            }
            fire(e);
            self.next += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_nudge_is_ticks_at_the_tempo_and_back() {
        // 100 bpm: 1.6 ticks to the millisecond.
        assert_eq!(nudge_ticks(-10, 100.0), -16);
        assert_eq!(nudge_ticks(0, 100.0), 0);
        // Held to the reach, a fifth of a step.
        assert_eq!(nudge_ticks(50, 300.0), REACH as i32);
        assert_eq!(nudge_ticks(-50, 300.0), -(REACH as i32));
        // Below about 63 bpm a tick is coarser than a millisecond and the trip
        // loses some, which is why an edit compares what a step shows, never
        // the ticks.
        for tempo in [82.0, 100.0, 120.0, 200.0] {
            for ms in -15..=15i8 {
                let back = ticks_nudge(nudge_ticks(ms, tempo), tempo);
                // Whole milliseconds survive wherever a tick is finer than one.
                assert_eq!(back, ms, "{ms} ms at {tempo} bpm");
            }
        }
    }

    use super::*;
    use crate::steps::{Transport, VELOCITY_MAX};

    const SR: f32 = 48_000.0;

    /// A cursor on its own transport, at the schedule's tempo and swing.
    struct Rig {
        t: Transport,
        c: Cursor,
        s: Schedule,
    }

    impl Rig {
        fn new(p: &StepParams) -> Self {
            Self::with(Schedule::from_steps(p), p)
        }

        fn with(s: Schedule, p: &StepParams) -> Self {
            let mut t = Transport::new(SR);
            t.set(&StepParams { on: true, ..*p });
            t.begin_block();
            Self {
                t,
                c: Cursor::new(),
                s,
            }
        }

        /// One frame: the cursor reads the beat, then the transport moves on.
        /// The events it fired, as the step each belongs to.
        fn fired(&mut self) -> Vec<u32> {
            let mut out = Vec::new();
            self.c.tick(&self.s, self.t.beat(), self.t.swing(), |e| {
                out.push((e.tick + REACH) / TICKS_PER_STEP)
            });
            self.t.advance(1.0);
            out
        }

        fn tick(&mut self) -> Option<u32> {
            self.fired().first().copied()
        }
    }

    fn triggers(p: &StepParams, frames: usize) -> Vec<usize> {
        let mut r = Rig::new(p);
        r.c.set_running(true);
        (0..frames).filter(|_| r.tick().is_some()).collect()
    }

    #[test]
    fn four_on_the_floor_at_120_is_every_half_second() {
        let p = StepParams {
            on: true,
            tempo_bpm: 120.0,
            length: 16,
            swing: 0.0,
            pattern: 0b0001_0001_0001_0001,
            pitches: [0; STEPS],
            holds: [0; STEPS],
            velocities: [VELOCITY_MAX; STEPS],
            nudges: [0; STEPS],
        };
        let t = triggers(&p, SR as usize * 4);
        assert_eq!(t.len(), 8, "{t:?}");
        for (i, at) in t.iter().enumerate() {
            assert_eq!(*at, i * 24_000, "{t:?}");
        }
    }

    #[test]
    fn four_steps_loop_every_beat_not_every_bar() {
        let p = StepParams {
            length: 4,
            pattern: 0b0001,
            ..Default::default()
        };
        assert_eq!(triggers(&p, SR as usize), vec![0, 24_000]);
    }

    #[test]
    fn swing_delays_the_even_steps_only() {
        let straight = StepParams {
            on: true,
            length: 4,
            pattern: 0b1111,
            ..Default::default()
        };
        let swung = StepParams {
            swing: 0.5,
            ..straight
        };
        let a = triggers(&straight, SR as usize / 2);
        let b = triggers(&swung, SR as usize / 2);
        assert_eq!(a, vec![0, 6_000, 12_000, 18_000]);
        assert_eq!(b, vec![0, 9_000, 12_000, 21_000]);
    }

    #[test]
    fn starting_begins_at_step_one_and_stopping_reports_none() {
        let p = StepParams {
            pattern: 0b1,
            length: 4,
            ..Default::default()
        };
        let mut r = Rig::new(&p);
        assert_eq!(r.tick(), None);
        assert_eq!(r.c.current(), None);
        let mut r = Rig::new(&p);
        r.c.set_running(true);
        for _ in 0..1_000 {
            r.tick();
        }
        assert_eq!(r.c.current(), Some(0));
        r.c.set_running(false);
        assert_eq!(r.c.current(), None);
        let mut r = Rig::new(&p);
        r.c.set_running(true);
        assert_eq!(r.tick(), Some(0), "restarting fires step one again");
    }

    #[test]
    fn a_trigger_says_which_step_fired() {
        let p = StepParams {
            length: 4,
            pattern: 0b1010,
            ..Default::default()
        };
        let mut r = Rig::new(&p);
        r.c.set_running(true);
        let fired: Vec<u32> = (0..24_000).filter_map(|_| r.tick()).collect();
        assert_eq!(fired, vec![1, 3]);
    }

    #[test]
    fn a_sixty_four_step_track_reaches_its_last_step_and_wraps() {
        let p = StepParams {
            length: 64,
            pattern: 1 | (1 << 63),
            ..Default::default()
        };
        let t = triggers(&p, SR as usize * 17);
        let at = |n: f32| (n * SR) as usize;
        assert_eq!(t.len(), 5, "{t:?}");
        for (got, want) in t.iter().zip([0.0, 7.875, 8.0, 15.875, 16.0]) {
            assert!(
                (*got as i64 - at(want) as i64).abs() <= 1,
                "{got} vs {want}"
            );
        }
    }

    #[test]
    fn a_step_past_the_tracks_length_never_plays() {
        let p = StepParams {
            length: 16,
            pattern: 1 << 20,
            ..Default::default()
        };
        assert!(triggers(&p, SR as usize * 6).is_empty());
    }

    /// The frame step `k` first triggers on, over a few bars at 120 bpm
    /// (a sixteenth is 6 000 samples at 48 kHz).
    fn first_trigger(p: &StepParams, k: usize) -> usize {
        let mut r = Rig::new(p);
        r.c.set_running(true);
        for frame in 0..SR as usize * 2 {
            if r.tick() == Some(k as u32) {
                return frame;
            }
        }
        panic!("step {k} never triggered");
    }

    fn only(k: usize, nudge: i8) -> StepParams {
        let mut p = StepParams {
            on: true,
            length: 16,
            pattern: 1 << k,
            ..Default::default()
        };
        p.nudges[k] = nudge;
        p
    }

    /// A tick is 25 samples here (0.52 ms), so a nudge in milliseconds lands
    /// within half a tick of where it was typed (guess 3 of epic 63).
    const HALF_TICK: i64 = 13;

    #[test]
    fn a_nudge_moves_a_step_by_that_many_milliseconds() {
        let on_the_grid = first_trigger(&only(4, 0), 4);
        assert_eq!(on_the_grid, 24_000, "step five at 120 bpm is 0.5 s in");
        // 15 ms late is 720 samples; 10 ms early is 480.
        let late = first_trigger(&only(4, 15), 4);
        let early = first_trigger(&only(4, -10), 4);
        assert!((late as i64 - 24_720).abs() <= HALF_TICK, "{late}");
        assert!((early as i64 - 23_520).abs() <= HALF_TICK, "{early}");
    }

    #[test]
    fn a_nudge_is_held_to_a_fifth_of_a_step_so_steps_never_swap() {
        // 50 ms is more than a fifth of a 125 ms step: held to 25 ms, which
        // is 1 200 samples, and 48 ticks is exactly that.
        let late = first_trigger(&only(4, 50), 4);
        assert_eq!(late, 24_000 + 1_200);
        let early = first_trigger(&only(4, -50), 4);
        assert_eq!(early, 24_000 - 1_200);
    }

    #[test]
    fn the_first_step_can_be_late_but_not_early() {
        assert_eq!(
            first_trigger(&only(0, -20), 0),
            0,
            "nothing comes before the start"
        );
        assert!((first_trigger(&only(0, 10), 0) as i64 - 480).abs() <= HALF_TICK);
    }

    #[test]
    fn nudged_steps_keep_their_order_and_each_fires_once_a_bar() {
        let mut p = StepParams {
            on: true,
            length: 16,
            pattern: 0xFFFF,
            swing: 0.5,
            ..Default::default()
        };
        for (i, n) in p.nudges.iter_mut().enumerate() {
            *n = if i % 2 == 0 { -50 } else { 50 };
        }
        let mut r = Rig::new(&p);
        r.c.set_running(true);
        let mut seen = Vec::new();
        for _ in 0..SR as usize * 4 {
            seen.extend(r.fired());
        }
        assert_eq!(seen.len(), 32, "{seen:?}");
        for bar in seen.chunks(16) {
            assert_eq!(bar, (0..16).collect::<Vec<u32>>().as_slice());
        }
    }

    #[test]
    fn no_nudge_leaves_the_grid_exactly_as_it_was() {
        let p = StepParams {
            pattern: 0xFFFF,
            ..Default::default()
        };
        let t = triggers(&p, SR as usize * 2);
        for (k, at) in t.iter().enumerate() {
            assert_eq!(*at, k * 6_000, "step {k}");
        }
    }

    #[test]
    fn a_track_switched_on_mid_play_waits_for_its_next_step() {
        let p = StepParams {
            length: 4,
            pattern: 0b1111,
            ..Default::default()
        };
        let mut r = Rig::new(&p);
        for _ in 0..3_000 {
            r.tick();
        }
        r.c.set_running(true);
        let fired: Vec<usize> = (0..12_000).filter(|_| r.tick().is_some()).collect();
        assert_eq!(
            fired,
            vec![3_000, 9_000],
            "steps two and three, not a late step one"
        );
    }

    // The tests below are the schedule's own.

    /// A schedule of plain events on a four-step loop.
    fn loop_of(ticks: &[u32]) -> (Schedule, StepParams) {
        let events = ticks
            .iter()
            .map(|&tick| Event {
                tick,
                velocity: 100,
                swung: swung_at(tick),
                ..Default::default()
            })
            .collect();
        let s = Schedule {
            events,
            length: 4 * TICKS_PER_STEP,
        };
        (s, StepParams::default())
    }

    #[test]
    fn a_note_at_tick_37_fires_at_its_own_sample() {
        // 37 / 240 of a 6 000 sample sixteenth is 925.
        let (s, p) = loop_of(&[37]);
        let mut r = Rig::with(s, &p);
        r.c.set_running(true);
        let at: Vec<usize> = (0..6_000).filter(|_| r.tick().is_some()).collect();
        assert_eq!(at, vec![925]);
    }

    #[test]
    fn an_off_grid_note_after_a_swung_one_waits_for_it() {
        // Tick 240 is step two, swung by half a step: 9 000. Tick 300 is
        // outside every step's reach, so unswung, and would be due at 7 500.
        assert!(swung_at(240) && !swung_at(300));
        let (s, mut p) = loop_of(&[240, 300]);
        p.swing = 0.5;
        let mut r = Rig::with(s, &p);
        r.c.set_running(true);
        let mut at = Vec::new();
        for f in 0..12_000 {
            for e in r.fired() {
                at.push((f, e));
            }
        }
        assert_eq!(at, vec![(9_000, 1), (9_000, 1)], "both on the swung frame");
    }

    #[test]
    fn a_note_past_the_length_never_fires() {
        let (s, p) = loop_of(&[0, 4 * TICKS_PER_STEP, 9 * TICKS_PER_STEP]);
        let mut r = Rig::with(s, &p);
        r.c.set_running(true);
        let at: Vec<usize> = (0..SR as usize * 2)
            .filter(|_| r.tick().is_some())
            .collect();
        assert_eq!(at, vec![0, 24_000, 48_000, 72_000]);
    }

    #[test]
    fn a_wrap_starts_again_from_the_first_event() {
        let (s, p) = loop_of(&[0, 480]);
        let mut r = Rig::with(s, &p);
        r.c.set_running(true);
        let at: Vec<usize> = (0..48_000).filter(|_| r.tick().is_some()).collect();
        assert_eq!(at, vec![0, 12_000, 24_000, 36_000]);
    }

    #[test]
    fn a_note_keeps_its_length_pitch_and_velocity_to_the_callback() {
        let s = Schedule {
            events: vec![Event {
                tick: 0,
                length: 22 * TICKS_PER_STEP,
                pitch: -5,
                velocity: 90,
                lane: 3,
                swung: false,
            }],
            length: 16 * TICKS_PER_STEP,
        };
        let mut r = Rig::with(s, &StepParams::default());
        r.c.set_running(true);
        let mut got = None;
        r.c.tick(&r.s, r.t.beat(), 0.0, |e| got = Some(*e));
        let e = got.expect("fires on the first frame");
        assert_eq!((e.length, e.pitch, e.velocity, e.lane), (5_280, -5, 90, 3));
    }

    #[test]
    fn a_seek_skips_what_a_new_schedule_has_already_passed() {
        let (s, p) = loop_of(&[0, 480, 720]);
        let mut r = Rig::with(s, &p);
        r.c.set_running(true);
        // Past tick 480 (12 000 samples), then a new schedule comes in.
        for _ in 0..13_000 {
            r.tick();
        }
        r.c.seek(&r.s, r.t.beat(), 0.0);
        let at: Vec<usize> = (0..6_000).filter(|_| r.tick().is_some()).collect();
        assert_eq!(at, vec![5_000], "only tick 720, at 18 000");
    }

    #[test]
    fn steps_become_events_with_their_values() {
        let mut p = StepParams {
            pattern: 0b1011,
            length: 4,
            ..Default::default()
        };
        p.pitches[1] = 100;
        p.holds[1] = 3;
        p.velocities[3] = 64;
        let s = Schedule::from_steps(&p);
        assert_eq!(s.length, 960);
        let ticks: Vec<u32> = s.events.iter().map(|e| e.tick).collect();
        assert_eq!(ticks, vec![0, 240, 720]);
        assert_eq!(s.events[1].pitch, PITCH_RANGE);
        assert_eq!(s.events[1].length, 720);
        assert_eq!(s.events[2].velocity, 64);
        assert!(!s.events[0].swung && s.events[1].swung && s.events[2].swung);
    }

    #[test]
    fn a_kit_pattern_becomes_hits_on_their_lanes() {
        let s = Schedule::from_kit(&KitPattern::default());
        // Two kicks, two snares, eight hats.
        assert_eq!(s.events.len(), 12);
        assert!(s.events.windows(2).all(|w| w[0].tick <= w[1].tick));
        let first = s.events[0];
        assert_eq!((first.tick, first.velocity), (0, crate::kit::HIT_MAX));
    }

    #[test]
    fn notes_make_the_schedule_steps_make() {
        // The same pattern as steps and as notes: the same events, which is
        // what keeps every render of a plain pattern bit for bit.
        let mut p = StepParams {
            pattern: 0b1011_0001,
            length: 8,
            ..Default::default()
        };
        p.pitches[4] = -5;
        p.holds[4] = 3;
        p.velocities[7] = 64;
        p.nudges[5] = 9;
        let notes = (0..8).filter(|k| (p.pattern >> k) & 1 == 1).map(|k| Event {
            tick: k as u32 * TICKS_PER_STEP + nudge_ticks(p.nudges[k], p.tempo_bpm).max(0) as u32,
            length: u32::from(p.holds[k]) * TICKS_PER_STEP,
            pitch: p.pitches[k],
            velocity: p.velocities[k],
            lane: 0,
            swung: false,
        });
        // Out of order on the way in, and one past the end.
        let mut notes: Vec<Event> = notes.rev().collect();
        notes.push(Event {
            tick: 8 * TICKS_PER_STEP,
            ..notes[0]
        });
        assert_eq!(
            Schedule::from_notes(8 * TICKS_PER_STEP, notes),
            Schedule::from_steps(&p)
        );
    }

    #[test]
    fn hits_on_one_tick_keep_their_lane_order() {
        let hit = |tick, lane| Event {
            tick,
            velocity: 100,
            lane,
            ..Event::default()
        };
        let s = Schedule::from_notes(
            TICKS_PER_STEP * 4,
            [hit(240, 3), hit(0, 5), hit(240, 1), hit(0, 2)],
        );
        let at: Vec<(u32, u8)> = s.events.iter().map(|e| (e.tick, e.lane)).collect();
        assert_eq!(at, vec![(0, 2), (0, 5), (240, 1), (240, 3)]);
        assert!(s.events[2].swung && !s.events[0].swung);
    }

    #[test]
    fn refilling_reuses_the_capacity() {
        let mut s = Schedule::with_capacity(STEPS);
        let cap = s.events.capacity();
        let ptr = s.events.as_ptr();
        s.refill_from_steps(&StepParams {
            pattern: u64::MAX,
            length: 64,
            ..Default::default()
        });
        assert_eq!(s.events.len(), 64);
        s.refill_from_steps(&StepParams::default());
        assert_eq!((s.events.capacity(), s.events.as_ptr()), (cap, ptr));
    }

    #[test]
    fn a_swapped_schedule_picks_up_where_the_transport_is() {
        // Four steps, swapped for sixteen halfway through a pass: nothing
        // already passed fires again, and what is still ahead does.
        let p = StepParams {
            length: 16,
            pattern: 0b1111_1111_1111_1111,
            ..Default::default()
        };
        let mut r = Rig::new(&p);
        r.c.set_running(true);
        let step = 6_000usize; // a sixteenth at 120 bpm
        let mut early = 0;
        for _ in 0..(step * 2 + 10) {
            early += r.fired().len();
        }
        assert_eq!(early, 3, "steps 0, 1 and 2");
        let longer = StepParams {
            length: 32,
            pattern: 0xFFFF_FFFF,
            ..p
        };
        r.s = Schedule::from_steps(&longer);
        r.c.resync(&r.s, r.t.beat(), r.t.swing());
        let mut fired = Vec::new();
        for f in 0..(step * 2) {
            if !r.fired().is_empty() {
                fired.push(f);
            }
        }
        assert_eq!(fired, vec![step - 10, step * 2 - 10], "steps 3 and 4 only");
    }

    // A schedule as long as a song (epic 64).

    fn note(tick: u32) -> Event {
        Event {
            tick,
            velocity: 100,
            ..Event::default()
        }
    }

    #[test]
    fn a_song_keeps_its_notes_past_four_bars_and_a_pattern_does_not() {
        let bar = 16 * TICKS_PER_STEP;
        let song = Schedule::from_events([note(0), note(999 * bar)], 1_000 * bar);
        assert_eq!((song.length, song.events.len()), (1_000 * bar, 2));
        let pattern = Schedule::from_notes(1_000 * bar, [note(0), note(999 * bar)]);
        assert_eq!((pattern.length, pattern.events.len()), (4 * bar, 1));
        let n = MAX_EVENTS as u32 + 1;
        let full = Schedule::from_events((0..n).map(note), n);
        assert_eq!(full.events.len(), 65_536);
    }

    #[test]
    fn a_note_at_bar_one_thousand_fires_once_on_its_own_sample() {
        let bar = 16 * TICKS_PER_STEP;
        // On the grid, and 37 ticks off it.
        let s = Schedule::from_events([note(999 * bar), note(999 * bar + 960 + 37)], 1_000 * bar);
        for sr in [48_000.0f32, 96_000.0] {
            // A sixteenth at 120 bpm.
            let len = sr / 8.0;
            let mut t = Transport::new(sr);
            t.set(&StepParams {
                on: true,
                ..Default::default()
            });
            t.begin_block();
            let mut c = Cursor::new();
            c.set_running(true);
            c.tick(&s, t.beat(), 0.0, |_| panic!("nothing on the first frame"));
            t.advance(1.0);
            // On to a few frames short of bar 1,000.
            let start = 999 * 16 * len as u64 - 8;
            let mut left = start - 1;
            while left > 0 {
                let n = left.min(1 << 20);
                t.advance(n as f32);
                left -= n;
            }
            let mut at = Vec::new();
            for frame in start..start + 6 * len as u64 {
                c.tick(&s, t.beat(), 0.0, |_| at.push(frame));
                t.advance(1.0);
            }
            let first = start + 8;
            let off = 4 * len as u64 + (37.0 * len / 240.0).ceil() as u64;
            assert_eq!(at, vec![first, first + off], "at {sr} Hz");
        }
    }

    #[test]
    fn a_resync_at_every_step_of_a_long_song_neither_drops_nor_doubles() {
        // 400 seconds at 85 bpm, where a sixteenth is not a whole number of
        // samples and the place passes 2^24 samples. A note on every step.
        let steps = 2_267u32;
        let s = Schedule::from_events(
            (0..steps).map(|k| note(k * TICKS_PER_STEP)),
            steps * TICKS_PER_STEP,
        );
        let p = StepParams {
            on: true,
            tempo_bpm: 85.0,
            swing: 0.2,
            ..Default::default()
        };
        let mut r = Rig::with(s, &p);
        r.c.set_running(true);
        let mut fired = Vec::new();
        let mut frame = 0u64;
        while fired.len() < steps as usize {
            let beat = *r.t.beat();
            // As the step begins, and on the frames either side of its note.
            let late = if beat.step % 2 == 1 {
                f64::from(0.2 * beat.len)
            } else {
                0.0
            };
            if beat.offset < 1.0 || (beat.offset - late).abs() < 2.0 {
                r.c.resync(&r.s, &beat, r.t.swing());
            }
            r.c.tick(&r.s, &beat, r.t.swing(), |e| {
                fired.push((e.tick / TICKS_PER_STEP, frame))
            });
            r.t.advance(1.0);
            frame += 1;
            assert!(frame < 401 * 48_000, "a note was dropped");
        }
        let len = f64::from(SR) * 60.0 / 85.0 / 4.0;
        for (k, (step, at)) in fired.iter().enumerate() {
            assert_eq!(*step, k as u32);
            let swing = if k % 2 == 1 { f64::from(0.2f32) } else { 0.0 };
            let want = (k as f64 + swing) * len;
            assert!((*at as f64 - want).abs() <= 1.0, "step {k}: {at} vs {want}");
        }
    }

    #[test]
    fn the_binary_search_finds_what_a_walk_from_the_start_would() {
        // Notes every 37 ticks under the heaviest swing, so a swung one often
        // waits while the one after it is already due.
        let length = 64 * TICKS_PER_STEP;
        let s = Schedule::from_events((0..length).step_by(37).map(note), length);
        let len = 6_000.0f32;
        for step in 0..64u64 {
            for offset in (-1..6_000).step_by(97) {
                let offset = f64::from(offset);
                let walked = s
                    .events
                    .iter()
                    .position(|e| !Cursor::reached(e, step, offset, len, 0.5))
                    .unwrap_or(s.events.len());
                let found = Cursor::place(&s, step, offset, len, 0.5);
                assert_eq!(found, walked, "step {step}, {offset} samples in");
            }
        }
    }

    /// The frame each event of a four-bar loop fires on, with the onsets as
    /// `f32` samples from the loop's start, which is how they were compared
    /// before a schedule could be as long as a song; or with the cursor.
    fn frames(s: &Schedule, bpm: f32, swing: f32, before: bool) -> Vec<usize> {
        let p = StepParams {
            on: true,
            tempo_bpm: bpm,
            swing,
            ..Default::default()
        };
        let mut r = Rig::with(s.clone(), &p);
        r.c.set_running(true);
        let mut at = Vec::with_capacity(s.events.len());
        let mut frame = 0;
        while at.len() < s.events.len() {
            let beat = *r.t.beat();
            let swing = r.t.swing();
            if before {
                let pos = beat.in_loop(64);
                while let Some(e) = s.events.get(at.len()) {
                    let whole = (e.tick / TICKS_PER_STEP) as f32 * beat.len;
                    let part =
                        ((e.tick % TICKS_PER_STEP) as f32 / TICKS_PER_STEP as f32) * beat.len;
                    let late = if e.swung { swing * beat.len } else { 0.0 };
                    if whole + part + late > pos {
                        break;
                    }
                    at.push(frame);
                }
            } else {
                r.c.tick(&r.s, &beat, swing, |_| at.push(frame));
            }
            r.t.advance(1.0);
            frame += 1;
        }
        at
    }

    #[test]
    fn every_tick_of_a_pattern_fires_where_it_did() {
        let length = 64 * TICKS_PER_STEP;
        let s = Schedule::from_events((0..length).map(note), length);
        // A sixteenth is whole samples at the first four, not at the last two.
        for (bpm, slack) in [
            (60.0, 0),
            (96.0, 0),
            (100.0, 0),
            (120.0, 0),
            (82.0, 1),
            (118.0, 1),
        ] {
            for swing in [0.0, 0.06, 0.12, 0.34, 0.5] {
                let was = frames(&s, bpm, swing, true);
                let now = frames(&s, bpm, swing, false);
                for (tick, (a, b)) in was.iter().zip(&now).enumerate() {
                    assert!(
                        a.abs_diff(*b) <= slack,
                        "tick {tick} at {bpm} bpm, swing {swing}: frame {a}, now {b}"
                    );
                }
            }
        }
    }

    fn hit(tick: u32, length: u32, velocity: u8) -> Event {
        Event {
            tick,
            length,
            velocity,
            ..Event::default()
        }
    }

    const BAR_TICKS: u32 = 16 * TICKS_PER_STEP;

    #[test]
    fn what_is_left_of_a_held_note_starts_where_it_lands() {
        // Four bars held from the start, a short note in bar five.
        let s = Schedule::from_events(
            [
                hit(0, 4 * BAR_TICKS, 100),
                hit(4 * BAR_TICKS + 960, 240, 90),
            ],
            8 * BAR_TICKS,
        );
        let left = s.held(32).expect("still held at bar three");
        assert_eq!(
            (left.tick, left.length, left.velocity),
            (2 * BAR_TICKS, 2 * BAR_TICKS, 100)
        );
        assert_eq!(s.held(0), None, "it starts there");
        assert_eq!(s.held(64), None, "it has ended");
        assert_eq!(s.held(80), None, "the last note before has ended");
    }

    #[test]
    fn a_cut_note_a_note_of_no_length_and_a_start_on_the_step_leave_nothing() {
        // The second note cut the first, and has ended.
        let cut = Schedule::from_events(
            [hit(0, 4 * BAR_TICKS, 100), hit(960, 240, 90)],
            4 * BAR_TICKS,
        );
        assert_eq!(cut.held(16), None);
        let open = Schedule::from_events([hit(0, 0, 100)], 4 * BAR_TICKS);
        assert_eq!(open.held(16), None);
        // A note nudged late still starts on the step; one further on does not.
        let long = hit(0, 4 * BAR_TICKS, 100);
        let late = Schedule::from_events([long, hit(BAR_TICKS + REACH, 0, 90)], 4 * BAR_TICKS);
        assert_eq!(late.held(16), None);
        let later = Schedule::from_events([long, hit(BAR_TICKS + 960, 0, 90)], 4 * BAR_TICKS);
        assert_eq!(later.held(16).map(|e| e.velocity), Some(100));
    }

    #[test]
    fn a_swung_and_nudged_last_note_is_played_before_every_jump() {
        // As late as a note inside a bar can be, under the heaviest swing, in
        // a region of one bar, with a resync on every step along the way.
        let tick = 15 * TICKS_PER_STEP + REACH;
        let s = Schedule::from_events([note(0), note(tick)], 4 * BAR_TICKS);
        let p = StepParams {
            on: true,
            swing: 0.5,
            ..Default::default()
        };
        let mut r = Rig::with(s, &p);
        r.t.set_region(Some((0, 16)));
        r.c.set_running(true);
        let mut fired = Vec::new();
        for frame in 0..4 * 96_000 {
            let beat = *r.t.beat();
            if beat.offset < 1.0 {
                r.c.resync(&r.s, &beat, r.t.swing());
            }
            r.c.tick(&r.s, &beat, r.t.swing(), |e| fired.push((frame, e.tick)));
            r.t.advance(1.0);
        }
        let late = 15 * 6_000 + 1_200 + 3_000;
        let want: Vec<(u32, u32)> = (0..4)
            .flat_map(|bar| [(bar * 96_000, 0), (bar * 96_000 + late, tick)])
            .collect();
        assert_eq!(fired, want);
    }
}

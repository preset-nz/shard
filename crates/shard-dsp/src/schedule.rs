//! A track's notes as the engine plays them: a schedule of events in ticks,
//! and a cursor that walks it against the shared transport (epic 63).
//!
//! A tick is a 240th of a sixteenth, so a quarter note is 960. A note starts
//! at a tick counted from the beginning of its pattern and lasts a number of
//! ticks, on or off the grid. The schedule is compiled on the command thread
//! and swapped in; nothing here allocates once it is built, and the
//! `refill_*` calls reuse the capacity they were made with.
//!
//! The cursor replaces `StepClock` and `KitClock`. On the grid it computes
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
/// The most events one schedule holds. A session that needs more is refused
/// where it is built, not allocated for on the audio thread.
pub const MAX_EVENTS: usize = 16_384;

/// One note, or one drum hit, placed in its pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Event {
    /// Where it starts, in ticks from the pattern's beginning.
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

/// A pattern's events, sorted by tick, and its length in ticks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Schedule {
    pub events: Vec<Event>,
    /// The pattern's length in ticks. Events at or past it are kept but never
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
    /// session builds from a track's notes on the command thread.
    ///
    /// Events are sorted by tick, and by lane within a tick, so a drums
    /// track's hits come in the order a step's lanes always did. One at or
    /// past `length` is left out (it is kept in the file, not played), pitch
    /// and velocity are held in range, and `swung` is set from the tick. At
    /// most `MAX_EVENTS` are kept; the host reports a track with more.
    pub fn from_notes(length: u32, notes: impl IntoIterator<Item = Event>) -> Self {
        let length = length.clamp(TICKS_PER_STEP, STEPS as u32 * TICKS_PER_STEP);
        let mut events: Vec<Event> = notes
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

    /// Where an event begins in its loop, in samples: `len` is a sixteenth.
    /// Written so a note on the grid computes what a step's onset always did.
    #[inline]
    fn onset(e: &Event, len: f32, swing: f32) -> f32 {
        let whole = (e.tick / TICKS_PER_STEP) as f32 * len;
        let part = ((e.tick % TICKS_PER_STEP) as f32 / TICKS_PER_STEP as f32) * len;
        let late = if e.swung { swing * len } else { 0.0 };
        whole + part + late
    }

    /// Skip to the first event not yet reached at `beat`: for after a new
    /// schedule has been swapped in, or a track joining mid-play.
    pub fn seek(&mut self, s: &Schedule, beat: &Beat, swing: f32) {
        let swing = swing.clamp(0.0, 0.5);
        let steps = (s.length / TICKS_PER_STEP).max(1);
        let pos = beat.in_loop(steps);
        self.next = s
            .events
            .iter()
            .position(|e| Self::onset(e, beat.len, swing) > pos)
            .unwrap_or(s.events.len());
    }

    /// Find the place in a schedule that has just been swapped in or refilled
    /// while the cursor runs: the events not yet reached (this frame's among
    /// them) are still to come, and the pass carries on, so a changed length
    /// doesn't replay the loop's start. Does nothing before the first frame,
    /// where `tick` places the cursor itself.
    pub fn resync(&mut self, s: &Schedule, beat: &Beat, swing: f32) {
        if !self.running || self.joining {
            return;
        }
        let swing = swing.clamp(0.0, 0.5);
        let steps = (s.length / TICKS_PER_STEP).max(1);
        let pos = beat.in_loop(steps);
        self.pass = Some(beat.step / u64::from(steps));
        // The last frame read `pos - 1`: what it reached has already fired.
        self.next = s
            .events
            .iter()
            .position(|e| Self::onset(e, beat.len, swing) > pos - 1.0)
            .unwrap_or(s.events.len());
    }

    /// This frame, at `beat` on the transport, which swings by `swing`. Calls
    /// `fire` for each event whose onset the frame reaches. Allocates nothing.
    #[inline]
    pub fn tick(&mut self, s: &Schedule, beat: &Beat, swing: f32, mut fire: impl FnMut(&Event)) {
        if !self.running {
            return;
        }
        let swing = swing.clamp(0.0, 0.5);
        let steps = (s.length / TICKS_PER_STEP).max(1);
        let pos = beat.in_loop(steps);
        let pass = beat.step / u64::from(steps);
        if core::mem::take(&mut self.joining) && (beat.step != 0 || beat.offset != 0.0) {
            self.seek(s, beat, swing);
        } else if self.pass != Some(pass) {
            self.next = 0;
        }
        self.pass = Some(pass);
        self.step = Some(((pos / beat.len) as u32).min(steps - 1));
        while let Some(e) = s.events.get(self.next) {
            if e.tick >= s.length || Self::onset(e, beat.len, swing) > pos {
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
}

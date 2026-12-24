//! A session with no sound card, rendered through the audio callback's own
//! hand-offs. The tests drive it block by block (`session_tests::rig`), and
//! `just examples` renders the node pages' clips with it.

use std::sync::Arc;

use shard_dsp::arrangement;
use shard_dsp::{Engine, ParamBank};

use crate::session::{Feeds, Session, Voices};
use crate::source;

pub use crate::source::drone;

/// A session and the engine inputs it feeds.
pub struct Offline {
    pub session: Session,
    /// The current patch's values, as the patch view reads them.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) bank: Arc<ParamBank>,
    pub(crate) arrangement: Arc<ParamBank>,
    /// The selected track's effect rows.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) track: Arc<ParamBank>,
    pub(crate) voices: Arc<Voices>,
    /// What the voice playing the current patch heard, as `render` writes it.
    pub(crate) heard: ParamBank,
    /// And what the selected track's effects did.
    pub(crate) track_heard: ParamBank,
}

impl Offline {
    /// A new session, as the app starts one: the built-in drone in the pool.
    pub fn new(sample_rate: f32) -> Self {
        let bank = Arc::new(ParamBank::new());
        let arrangement = Arc::new(ParamBank::for_table(arrangement::params()));
        let track = Arc::new(ParamBank::new());
        let voices = Arc::new(Voices::new());
        voices.prime();
        let feeds = Feeds {
            bank: Arc::clone(&bank),
            arrangement: Arc::clone(&arrangement),
            track: Arc::clone(&track),
            voices: Arc::clone(&voices),
        };
        let drone = Arc::new(source::startup_drone(sample_rate));
        let session = Session::new(feeds, drone, sample_rate).expect("a session starts");
        Self {
            session,
            bank,
            arrangement,
            track,
            voices,
            heard: ParamBank::new(),
            track_heard: ParamBank::new(),
        }
    }

    /// Voice `i`'s feed: track `i`'s, or the audition's.
    #[cfg(test)]
    pub(crate) fn voice(&self, i: usize) -> &crate::session::VoiceFeed {
        &self.voices.voice[i]
    }

    /// What voice `i` was last handed, read back as the steps it plays: the
    /// notes of its track's pattern, read once from the start of the song,
    /// within reach of a step, on the grid of `StepParams`. Its
    /// tempo and swing are the transport's, not read back here.
    #[cfg(test)]
    pub(crate) fn voice_steps(&self, i: usize) -> shard_dsp::StepParams {
        let mut p = shard_dsp::StepParams {
            pattern: 0,
            ..Default::default()
        };
        let Some((on, schedule)) = self.session.handed_voice(i) else {
            return shard_dsp::StepParams { on: false, ..p };
        };
        p.on = on;
        p.length = self
            .session
            .tracker()
            .melody()
            .nth(i)
            .map_or(16, |t| t.length);
        let end = p.length * shard_dsp::schedule::TICKS_PER_STEP;
        for e in schedule.events.iter().filter(|e| e.tick < end) {
            let k = crate::notes::owner(e.tick);
            p.pattern |= 1 << k;
            p.pitches[k] = e.pitch;
            p.holds[k] = (e.length / shard_dsp::schedule::TICKS_PER_STEP) as u8;
            p.velocities[k] = e.velocity;
        }
        p
    }

    /// What kit `k` was last handed, read back as a grid and a sound: each
    /// hit on the step it is in reach of.
    #[cfg(test)]
    pub(crate) fn kit_grid(&self, k: usize) -> (shard_dsp::KitPattern, shard_dsp::KitParams) {
        let Some((schedule, params, _)) = self.session.handed_kit(k) else {
            return Default::default();
        };
        let length = self
            .session
            .tracker()
            .drums()
            .nth(k)
            .map_or(16, |t| t.length);
        let end = length * shard_dsp::schedule::TICKS_PER_STEP;
        let mut grid = shard_dsp::KitPattern {
            length,
            hits: [[0; shard_dsp::steps::STEPS]; shard_dsp::kit::MAX_LANES],
        };
        for e in schedule.events.iter().filter(|e| e.tick < end) {
            grid.hits[usize::from(e.lane)][crate::notes::owner(e.tick)] = e.velocity;
        }
        (grid, params)
    }

    /// One block through the audio callback's own hand-offs and render, as
    /// `lib.rs` makes them, then what `meters` frees collected.
    pub(crate) fn block(&self, e: &mut Engine, out: &mut [f32], held: &mut crate::Held) {
        crate::hand_over(e, &self.voices, &self.arrangement, held);
        crate::render(e, &self.voices, &self.heard, &self.track_heard, out);
        self.voices.collect_retired();
    }

    /// `seconds` of interleaved stereo with the transport running, as the app
    /// plays it after Play.
    pub fn render(&self, sample_rate: f32, seconds: f32) -> Vec<f32> {
        self.render_with(sample_rate, seconds, |_| {})
    }

    /// `render`, calling `at` before every block with the time in seconds, so
    /// a control can be moved or played while it runs.
    pub fn render_with(&self, sample_rate: f32, seconds: f32, mut at: impl FnMut(f32)) -> Vec<f32> {
        const BLOCK: usize = 256;
        let mut e = Engine::new(sample_rate, crate::LIVE_MAX_GRAINS);
        let mut held = crate::Held::new();
        let frames = (sample_rate * seconds) as usize;
        let mut out = vec![0.0f32; BLOCK * 2];
        // One block stopped, so the session's hand-offs have landed before
        // Play, as they have in the app: a step on the downbeat sounds.
        at(0.0);
        self.block(&mut e, &mut out, &mut held);
        // A track's effects start a channel a block while stopped: enough
        // blocks for all of them, and none when no track has any.
        while e.strips_starting() {
            self.block(&mut e, &mut out, &mut held);
        }
        e.set_playing(true);
        let mut all = Vec::with_capacity(frames * 2 + BLOCK * 2);
        while all.len() < frames * 2 {
            at((all.len() / 2) as f32 / sample_rate);
            self.block(&mut e, &mut out, &mut held);
            all.extend_from_slice(&out);
        }
        all.truncate(frames * 2);
        all
    }
}

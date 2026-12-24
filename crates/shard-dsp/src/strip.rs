//! A strip: one channel's own effect chain (epic 65), between what the channel
//! plays (a voice's patch, or a kit) and its dip, gate and fader. The engine
//! holds one per channel, numbered as the faders are, the voices then the
//! kits.
//!
//! A strip is read from a patch-shaped bank, of which only the `fx.*` rows
//! count: it runs `Chain::front`, so the filter and the output are never
//! heard. **An empty strip is not run at all** (`live`), so a channel without
//! effects does the same arithmetic as before there were strips.
//!
//! The strip's life is the track's, not the voice's: a voice switched out to
//! have its material swapped keeps its strip running. `set_active` says
//! whether there is a track.
//!
//! **Its rows can follow global LFOs**, and nothing else: a track has no
//! modulators of its own. The links are a `ModSet` with no LFOs in it, swapped
//! in as a voice's is, and `follow` reads the values through it once a block,
//! after the globals have moved. They are the track's too, so another track
//! landing drops them (`place`) until its own are handed in.

use crate::chain::{Chain, ChainParams, ChainSlots, FxParams, BYPASS_MS, DUCK_MS};
use crate::modulation::{Globals, ModSet};
use crate::params::{index_of, ParamBank, PARAMS};
use crate::smooth::Ramp;

/// Where a patch-shaped bank's chain rows are. Panics on a miss, since the
/// table is a compile-time constant.
pub(crate) fn slots() -> ChainSlots {
    ChainSlots::resolve(|id| index_of(id).unwrap_or_else(|| panic!("missing row: {id}")))
}

pub(crate) struct Strip {
    chain: Chain,
    /// The track's values as the hand set them, indexed as `PARAMS`, and its
    /// links to global LFOs, which count only while `linked`.
    hand: Box<[f32]>,
    mods: ModSet,
    linked: bool,
    /// The values it runs on.
    now: ChainParams,
    /// Another track's values, waiting for the old one's sound to fade out.
    next: Option<ChainParams>,
    /// There is a track on this channel.
    active: bool,
    /// The track has gone and the strip is still sounding.
    ringing: bool,
    /// On its way out: a removed melody track's, which goes with its voice,
    /// or a ring that has had `max` samples.
    dying: bool,
    /// What it holds next arrives rather than being edited in: the transport
    /// has started, or a track has landed. Nothing of it has been heard, so
    /// its effects start all the way in.
    arriving: bool,
    /// Waiting its turn to start effects with none running: silent, since
    /// passing through would put the channel out dry.
    held: bool,
    /// A frame has gone through since it last forgot, so there may be sound
    /// inside, and the channel's fader and gate have been following.
    ran: bool,
    /// Over everything the strip puts out, at exactly one unless it is
    /// leaving.
    fade: Ramp,
    /// Samples rung since the track went, and how many of the last of them
    /// were under the floor.
    rung: u32,
    quiet: u32,
    /// The ring's limits (`Engine`'s tail floor and times).
    floor: f32,
    quiet_needed: u32,
    max: u32,
    /// A kit's strip rings out; a voice's fades with its track.
    kit: bool,
    sample_rate: f32,
}

/// When a strip that rings has finished: under `floor` for `quiet` seconds,
/// or `max` seconds after its track went.
#[derive(Clone, Copy)]
pub(crate) struct Tail {
    pub floor: f32,
    pub quiet: f32,
    pub max: f32,
}

impl Strip {
    /// Empty and off. Everything an effect needs is allocated here. `salt`
    /// goes into every random source (`rng::salt`).
    pub fn new(sample_rate: f32, s: &ChainSlots, salt: u32, kit: bool, tail: Tail) -> Self {
        let mut fade = Ramp::new(1.0);
        fade.set_time(DUCK_MS, sample_rate);
        Self {
            chain: Chain::new(sample_rate, &PARAMS, s, salt),
            hand: PARAMS.iter().map(|p| p.default).collect(),
            mods: ModSet::empty(),
            linked: false,
            now: ChainParams::read(s, |i| PARAMS[i].default, |i| PARAMS[i].default),
            next: None,
            active: false,
            ringing: false,
            dying: false,
            arriving: false,
            held: false,
            ran: false,
            fade,
            rung: 0,
            quiet: 0,
            floor: tail.floor,
            quiet_needed: (tail.quiet * sample_rate) as u32,
            max: (tail.max * sample_rate) as u32,
            kit,
            sample_rate,
        }
    }

    /// Whether the strip has anything to do. When not, the engine leaves the
    /// channel's signal alone.
    #[inline]
    pub fn live(&self) -> bool {
        self.fade.value() != 1.0
            || self.next.is_some()
            || ((self.active || self.ringing) && self.holds_effects())
    }

    /// Live with something in it: what a fade is for.
    #[inline]
    pub fn sounding(&self) -> bool {
        self.ran && self.live()
    }

    /// Effects ordered, or still running on their way out.
    #[inline]
    fn holds_effects(&self) -> bool {
        !self.now.order.is_empty() || !self.chain.is_idle()
    }

    /// The track's values, once a block. While another track's are waiting,
    /// these are its.
    pub fn set(&mut self, s: &ChainSlots, bank: &ParamBank) {
        self.take(bank);
        self.resolve(s);
    }

    /// `bank`'s values as the hand's.
    fn take(&mut self, bank: &ParamBank) {
        debug_assert_eq!(bank.defs().len(), PARAMS.len(), "a patch-shaped bank");
        for (slot, v) in self.hand.iter_mut().enumerate() {
            *v = bank.get(slot);
        }
    }

    /// The hand's values, bent by the links.
    fn read(&self, s: &ChainSlots) -> ChainParams {
        ChainParams::read(s, |i| self.heard(i, self.hand[i]), |i| self.hand[i])
    }

    /// What the strip plays for row `slot` when the hand has it at `base`.
    #[inline]
    pub fn heard(&self, slot: usize, base: f32) -> f32 {
        if self.linked {
            self.mods.apply(slot, base)
        } else {
            base
        }
    }

    /// The values to run on, read again: those of the track waiting, if one
    /// is, and the leaving one's stay where they were.
    fn resolve(&mut self, s: &ChainSlots) {
        let p = self.read(s);
        match &mut self.next {
            Some(next) => *next = p,
            None => self.now = p,
        }
    }

    /// Swap in the track's links and hand back the old set, to be dropped
    /// anywhere but here. After `place`, which drops the last track's.
    pub fn set_modulation(&mut self, s: &ChainSlots, mut next: ModSet) -> ModSet {
        next.inherit(&self.mods);
        self.linked = next.has_links();
        let old = std::mem::replace(&mut self.mods, next);
        self.resolve(s);
        old
    }

    /// Once a block, after the global LFOs have moved and before
    /// `begin_block`: the linked rows where the globals now have them.
    #[inline]
    pub fn follow(&mut self, s: &ChainSlots, globals: &Globals) {
        if self.linked {
            self.mods.follow(globals);
            self.resolve(s);
        }
    }

    /// Another track has landed on this channel, with these values. What the
    /// last one left fades out over `DUCK_MS` and is forgotten, and so does a
    /// channel playing dry when the new track brings effects. `playing` is
    /// whether anything can be heard to fade.
    pub fn place(&mut self, s: &ChainSlots, bank: &ParamBank, playing: bool) {
        self.linked = false;
        self.take(bank);
        let p = self.read(s);
        if playing && (self.sounding() || !p.order.is_empty()) {
            self.next = Some(p);
            self.fade.set_time(DUCK_MS, self.sample_rate);
        } else {
            self.now = p;
            self.next = None;
            self.clear();
        }
        self.arriving = true;
        self.dying = false;
        self.rung = 0;
        self.quiet = 0;
    }

    /// Whether there is a track on the channel. Switched off while playing, a
    /// kit's strip rings out and a voice's fades with the voice.
    pub fn set_active(&mut self, on: bool, playing: bool) {
        if on == self.active {
            return;
        }
        self.active = on;
        self.rung = 0;
        self.quiet = 0;
        if on {
            self.arriving = true;
            self.ringing = false;
            self.dying = false;
            return;
        }
        // Gone before its new values could land: they are nobody's now.
        self.next = None;
        if !playing || !self.ran || !self.holds_effects() {
            self.end();
            return;
        }
        self.ringing = true;
        self.dying = !self.kit;
        if self.dying {
            self.fade.set_time(BYPASS_MS, self.sample_rate);
        }
    }

    /// The ring is over: forget it all.
    fn end(&mut self) {
        self.ringing = false;
        self.dying = false;
        self.clear();
    }

    /// Nothing held: no effect running, so each one the order names is new to
    /// the next `prepare`.
    fn clear(&mut self) {
        self.ran = false;
        self.chain.forget(&self.now);
    }

    /// The transport starting or stopping: nothing it holds is heard again.
    /// Cheap, since the delay lines are cleared when an effect next starts
    /// (`prime`, `begin_block`).
    pub fn forget(&mut self) {
        if let Some(next) = self.next.take() {
            self.now = next;
        }
        self.fade.set(1.0);
        self.rung = 0;
        self.quiet = 0;
        self.ringing = false;
        self.dying = false;
        // Only what has run: effects started while stopped hold nothing and
        // stay ready.
        if self.ran {
            self.clear();
        }
        self.held = false;
        self.arriving = true;
        // Effects started while stopped are all the way in from the first
        // frame, and one removed since is gone.
        self.chain.settle(&self.now);
    }

    /// Effects started with the transport stopped, where nothing is heard.
    pub fn settle(&mut self) {
        self.chain.settle(&self.now);
    }

    /// Whether the next `begin_block` has effects to start, which clears
    /// their delay lines.
    #[inline]
    pub fn starting(&self) -> bool {
        (self.active || self.ringing) && self.live() && self.chain.starts(&self.now.order)
    }

    /// Once a block, before the first frame. Starting an effect clears its
    /// delay lines, which costs too much for every channel to do in one
    /// block: `may_start` lets one of them, and the others wait their turn,
    /// silent if they have nothing running.
    pub fn begin_block(&mut self, may_start: &mut bool) {
        // Another track's values are still waiting, so it hasn't arrived.
        let arriving = self.next.is_none() && std::mem::take(&mut self.arriving);
        let held = std::mem::take(&mut self.held);
        // With no track and nothing ringing, only a fade is left to finish.
        if !self.live() || !(self.active || self.ringing) {
            return;
        }
        if self.chain.starts(&self.now.order) && !std::mem::take(may_start) {
            if self.chain.is_idle() {
                self.held = true;
                if arriving {
                    // Nothing of it has been heard: silent at once.
                    self.fade.set(0.0);
                    self.arriving = true;
                }
            }
            return;
        }
        self.chain.prepare(&self.now);
        // All the way in, and the strip's own fade brings it up.
        if arriving || held {
            self.chain.settle(&self.now);
        }
    }

    /// One frame through the strip. Only for a strip that was `live` at the
    /// start of the block.
    #[inline]
    pub fn frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.ran = true;
        let (l, r) = self.chain.front(l, r, &self.now);
        let leaving = self.next.is_some() || self.dying;
        let g = self
            .fade
            .process(if leaving || self.held { 0.0 } else { 1.0 });
        let (l, r) = (l * g, r * g);
        if leaving && g == 0.0 {
            // Silent: swap, or finish. Either way the fade comes back up over
            // an empty chain, and an effect fades itself in from there.
            self.fade.set_time(DUCK_MS, self.sample_rate);
            if let Some(next) = self.next.take() {
                self.now = next;
                self.clear();
                // Its effects start at the next block: nothing dry till then.
                self.held = !self.now.order.is_empty();
                self.arriving = true;
            } else {
                self.end();
            }
        } else if self.ringing && !self.dying {
            self.rung = self.rung.saturating_add(1);
            self.quiet = if l.abs().max(r.abs()) < self.floor {
                self.quiet + 1
            } else {
                0
            };
            // An echo is silent between its repeats, so the quiet has to
            // outlast the longest gap.
            if self.quiet >= self.quiet_needed && self.quiet >= self.quiet_needed + self.gap() {
                self.end();
            } else if self.rung >= self.max {
                self.dying = true;
                self.fade.set_time(BYPASS_MS, self.sample_rate);
            }
        }
        (l, r)
    }

    /// The longest the chain can be silent with more still to come, in
    /// samples.
    pub fn gap(&self) -> u32 {
        let ms = self
            .now
            .order
            .as_slice()
            .iter()
            .map(|&n| match &self.now.inst[n as usize].p {
                FxParams::Delay(p) => p.time_ms,
                FxParams::Echo(p) => p.time_ms,
                FxParams::Rise(p) => p.time_ms,
                FxParams::Bands(p) => p.time_ms,
                FxParams::Reverb(p) => p.predelay_ms,
                _ => 0.0,
            })
            .fold(0.0f32, f32::max);
        (ms * 0.001 * self.sample_rate) as u32
    }
}

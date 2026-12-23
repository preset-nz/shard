//! What Play plays (epic 64, guess 1; Georg, 2026-10-13). The patch's `Loop`
//! and `Once` voice the current patch alone on `AUDITION`, steps off, at
//! unity, and nothing else: every other voice and kit is handed nothing. The
//! timeline's three play every track from a place on the transport. A session
//! choice, never an edit.

use std::sync::atomic::Ordering;

use shard_dsp::{Alone, Engine, Mix, KITS, VOICES};

use crate::clips::ClipEdit;
use crate::object_model::BAR_TICKS;
use crate::session::{PatchPlay, PlayMode, TimelinePlay, AUDITION};
use crate::session_tests::{melody_rig as rig, Rig};

const LOOP: PlayMode = PlayMode::Patch(PatchPlay::Loop);
const ONCE: PlayMode = PlayMode::Patch(PatchPlay::Once);
const SONG: PlayMode = PlayMode::Timeline(TimelinePlay::Song);
const TIMELINE_LOOP: PlayMode = PlayMode::Timeline(TimelinePlay::Loop);
const TIMELINE_ONCE: PlayMode = PlayMode::Timeline(TimelinePlay::Once);

fn active(r: &Rig, i: usize) -> bool {
    r.voice(i).active.load(Ordering::Relaxed)
}

fn kit_active(r: &Rig, k: usize) -> bool {
    r.voices.kits[k].active.load(Ordering::Relaxed)
}

fn size(r: &Rig, voice: usize) -> f32 {
    r.voice(voice).bank.get_by_id("grain.size").unwrap()
}

/// Two tracks on two patches, track 2's patch current, a drums track too.
fn song(r: &Rig) {
    r.session.set_param("grain.size", 80.0).unwrap();
    r.session.new_patch().unwrap();
    r.session.set_param("grain.size", 120.0).unwrap();
    r.session.add_track(false).unwrap();
    r.session.add_track(true).unwrap();
}

#[test]
fn the_timeline_loop_is_the_default_and_plays_every_track() {
    let r = rig();
    song(&r);
    assert_eq!(r.session.play_mode(), TIMELINE_LOOP);
    assert_eq!(r.voices.alone.load(Ordering::Relaxed), Alone::Song.bits());
    assert!(active(&r, 0) && active(&r, 1) && !active(&r, AUDITION));
    assert!(kit_active(&r, 0));
}

#[test]
fn alone_voices_the_current_patch_on_audition_even_when_a_track_plays_it() {
    for mode in [LOOP, ONCE] {
        let r = rig();
        song(&r);
        // Track 2 plays the current patch, and is selected.
        r.session.select_track(1).unwrap();
        r.session.set_mute(1, true).unwrap();
        r.session.set_solo(0, true).unwrap();
        r.session.set_play_mode(mode);

        assert_eq!(r.voices.alone.load(Ordering::Relaxed), mode.alone().bits());
        for i in 0..VOICES {
            assert_eq!(active(&r, i), i == AUDITION, "{mode:?}: voice {i}");
        }
        assert!(
            (0..KITS).all(|k| !kit_active(&r, k)),
            "{mode:?}: a kit plays"
        );
        assert_eq!(size(&r, AUDITION), 120.0, "{mode:?}: the current patch");
        let steps = r.voice_steps(AUDITION);
        assert!(!steps.on, "{mode:?}: steps are off");
        assert_eq!(r.voice(AUDITION).gain(), 1.0, "{mode:?}: unity");
        assert_eq!(r.voices.shown(), Some(AUDITION));
        // No track's mute or solo reaches it: it is safe from solos.
        let mix = Mix::from_bits(r.voice(AUDITION).mix.load(Ordering::Relaxed));
        assert!(!mix.mute && !mix.solo && mix.solo_safe, "{mode:?}: {mix:?}");

        // Selecting another patch moves it; selecting a track too.
        let first = r.session.patches()[0].id;
        r.session.select_patch(first).unwrap();
        assert_eq!(size(&r, AUDITION), 80.0);
        assert!(active(&r, AUDITION) && !active(&r, 0) && !active(&r, 1));
        r.session.select_track(0).unwrap();
        assert!(active(&r, AUDITION) && !active(&r, 0));

        // Back to the song: the tracks play again, the audition is gone.
        r.session.set_play_mode(SONG);
        assert!(active(&r, 0) && active(&r, 1) && !active(&r, AUDITION));
        assert!(kit_active(&r, 0));
        assert_eq!(size(&r, 0), 80.0);
        assert_eq!(size(&r, 1), 120.0);
    }
}

#[test]
fn alone_plays_even_with_every_voice_on_a_track() {
    let r = rig();
    while r.session.track_count() < VOICES {
        r.session.add_track(false).unwrap();
    }
    r.session.set_play_mode(LOOP);
    assert!(active(&r, AUDITION));
    assert!((0..AUDITION).all(|i| !active(&r, i)));
    assert!(!r.voice_steps(AUDITION).on);
}

#[test]
fn the_mode_is_no_edit_no_unsaved_mark_and_not_in_the_file() {
    let r = rig();
    song(&r);
    let dir = std::env::temp_dir().join(format!("shard-playmode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mode.shard");
    r.session.save(&path).unwrap();
    let history = r.session.history_labels();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!r.session.is_unsaved());

    r.session.set_play_mode(ONCE);
    r.session.set_play_mode(LOOP);
    assert_eq!(r.session.history_labels(), history, "the mode made a step");
    assert!(
        !r.session.is_unsaved(),
        "the mode marked the session unsaved"
    );
    r.session.save(&path).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);

    // It is the session's: a new document and an open leave it be.
    r.session.new_document(2).unwrap();
    assert_eq!(r.session.play_mode(), LOOP);
    assert!(active(&r, AUDITION) && !active(&r, 0));
    r.session.open(&path).unwrap();
    assert_eq!(r.session.play_mode(), LOOP);
    assert!(active(&r, AUDITION) && !active(&r, 0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_mode_serialises_as_a_lowercase_word() {
    for (mode, word) in [
        (SONG, r#"{"timeline":"song"}"#),
        (TIMELINE_LOOP, r#"{"timeline":"loop"}"#),
        (TIMELINE_ONCE, r#"{"timeline":"once"}"#),
        (LOOP, r#"{"patch":"loop"}"#),
        (ONCE, r#"{"patch":"once"}"#),
    ] {
        assert_eq!(serde_json::to_string(&mode).unwrap(), word);
        assert_eq!(serde_json::from_str::<PlayMode>(word).unwrap(), mode);
    }
}

#[test]
fn through_the_callbacks_hand_offs_once_ends_by_itself_and_loop_does_not() {
    for (mode, ends) in [(ONCE, true), (LOOP, false)] {
        let r = rig();
        song(&r);
        r.session.set_play_mode(mode);
        let mut e = Engine::new(48_000.0, 64);
        let mut held = crate::Held::new();
        let mut out = vec![0.0f32; 2048];
        // Play: the first block wakes the voice, then the pass runs.
        r.block(&mut e, &mut out, &mut held);
        e.set_playing(true);
        let mut heard = 0.0f32;
        let mut blocks = 0;
        while e.playing() && blocks < 3_000 {
            r.block(&mut e, &mut out, &mut held);
            heard = out.iter().fold(heard, |m, s| m.max(s.abs()));
            blocks += 1;
        }
        assert_eq!(!e.playing(), ends, "{mode:?}: after {blocks} blocks");
        assert!(heard > 0.01, "{mode:?}: the patch was silent");
        if ends {
            r.block(&mut e, &mut out, &mut held);
            assert!(out.iter().all(|s| *s == 0.0));
        }
    }
}

/// One Play through the callback's hand-offs: the bars the transport was in,
/// in the order it entered them, whether it stopped by itself, and the peak of
/// each bar entered.
struct Played {
    bars: Vec<u64>,
    peaks: Vec<f32>,
    stopped: bool,
}

/// Plays `r` until it stops or has entered `bars` bars, calling `at` before
/// every block with the bars entered so far.
fn play(r: &Rig, bars: usize, mut at: impl FnMut(&[u64])) -> Played {
    let mut e = Engine::new(48_000.0, 64);
    let mut held = crate::Held::new();
    let mut out = vec![0.0f32; 512];
    r.block(&mut e, &mut out, &mut held);
    e.set_playing(true);
    let mut p = Played {
        bars: Vec::new(),
        peaks: Vec::new(),
        stopped: false,
    };
    // Twelve bars of 2 s are far inside this.
    for _ in 0..10_000 {
        at(&p.bars);
        r.block(&mut e, &mut out, &mut held);
        if !e.playing() {
            p.stopped = true;
            return p;
        }
        let bar = e.song_tick().expect("running") / u64::from(BAR_TICKS);
        if p.bars.last() != Some(&bar) {
            if p.bars.len() == bars {
                return p;
            }
            p.bars.push(bar);
            p.peaks.push(0.0);
        }
        let peak = p.peaks.last_mut().expect("a bar");
        *peak = out.iter().fold(*peak, |m, s| m.max(s.abs()));
    }
    panic!("neither stopped nor got to {bars} bars: {:?}", p.bars);
}

/// A one-bar beat in a clip four bars long, the loop region bars 2 and 3
/// (counted here from zero: 1 and 2).
fn four_bars() -> Rig {
    let r = rig();
    let clip = r.session.timeline().tracks[0].clips[0].id;
    r.session
        .edit_clips(&ClipEdit::Resize {
            clip,
            start: 0,
            length: 4 * BAR_TICKS,
        })
        .unwrap();
    r.session
        .edit_clips(&ClipEdit::SetLoop {
            start: BAR_TICKS,
            end: 3 * BAR_TICKS,
        })
        .unwrap();
    r
}

/// The bars up to where the song or pass ends: what follows is the tail,
/// which counts on.
fn assert_ends(p: &Played, before: &[u64], end: u64, what: &str) {
    assert!(p.stopped, "{what}: never stopped, {:?}", p.bars);
    let n = before.len();
    assert_eq!(p.bars.get(..n), Some(before), "{what}: {:?}", p.bars);
    for (i, &bar) in p.bars.iter().enumerate().skip(n) {
        assert_eq!(bar, end + (i - n) as u64, "{what}: {:?}", p.bars);
    }
    assert!(p.peaks[..n].iter().all(|v| *v > 0.01), "{what}: silence");
}

/// Guess 1's table, with the playhead before, inside and past the region.
#[test]
fn song_starts_at_the_playhead_and_ends_after_the_last_clip() {
    for (from, bars) in [(0, &[0, 1, 2, 3][..]), (2, &[2, 3]), (3, &[3])] {
        let r = four_bars();
        r.session.set_play_mode(SONG);
        r.session.seek(from * BAR_TICKS, false);
        let p = play(&r, 12, |_| {});
        assert_ends(&p, bars, 4, &format!("from bar {from}"));
    }
}

#[test]
fn song_from_past_its_end_stops_without_a_sound() {
    let r = four_bars();
    r.session.set_play_mode(SONG);
    r.session.seek(6 * BAR_TICKS, false);
    let p = play(&r, 12, |_| {});
    assert!(p.stopped);
    assert_eq!(p.bars, [6]);
    assert_eq!(p.peaks, [0.0]);
}

#[test]
fn loop_starts_at_the_playhead_before_the_regions_end_and_never_stops() {
    for (from, bars) in [
        (0, [0, 1, 2, 1, 2, 1]),
        (2, [2, 1, 2, 1, 2, 1]),
        (3, [1, 2, 1, 2, 1, 2]),
    ] {
        let r = four_bars();
        r.session.set_play_mode(TIMELINE_LOOP);
        r.session.seek(from * BAR_TICKS, false);
        let p = play(&r, bars.len(), |_| {});
        assert!(!p.stopped, "from bar {from}");
        assert_eq!(p.bars, bars, "from bar {from}");
        assert!(p.peaks.iter().all(|v| *v > 0.01), "from bar {from}");
    }
}

#[test]
fn once_plays_the_region_from_its_start_wherever_the_playhead_is() {
    for from in [0, 2, 3] {
        let r = four_bars();
        r.session.set_play_mode(TIMELINE_ONCE);
        r.session.seek(from * BAR_TICKS, false);
        let p = play(&r, 12, |_| {});
        assert_ends(&p, &[1, 2], 3, &format!("from bar {from}"));
    }
}

#[test]
fn a_seek_while_playing_lands_on_the_next_bar_and_leaves_the_start() {
    let r = four_bars();
    r.session.set_play_mode(SONG);
    let mut asked = false;
    let p = play(&r, 12, |bars| {
        if !asked && bars == [0] {
            asked = true;
            // Inside bar 3: taken to its start.
            r.session.seek(3 * BAR_TICKS + 700, true);
        }
    });
    assert_ends(&p, &[0, 3], 4, "a seek");
    assert_eq!(
        r.session.playhead(),
        0,
        "Stop goes back to where Play began"
    );
}

#[test]
fn a_mode_button_while_playing_changes_how_it_goes_on_not_where_it_is() {
    let r = four_bars();
    let mut pressed = false;
    // The loop, then Once in the region's first bar: it finishes the pass.
    let p = play(&r, 12, |bars| {
        if !pressed && bars == [0, 1] {
            pressed = true;
            r.session.set_play_mode(TIMELINE_ONCE);
        }
    });
    assert_ends(&p, &[0, 1, 2], 3, "Once, mid-loop");
}

#[test]
fn a_new_document_puts_the_playhead_back_at_the_start() {
    let r = four_bars();
    r.session.seek(2 * BAR_TICKS + 1, false);
    assert_eq!(r.session.playhead(), u64::from(2 * BAR_TICKS));
    assert_eq!(r.voices.start(), 32, "handed to the engine");
    r.session.new_document(2).unwrap();
    assert_eq!(r.session.playhead(), 0);
    assert_eq!(r.voices.start(), 0);
}

#[test]
fn the_playhead_is_no_edit_and_selecting_changes_no_mode_or_place() {
    let r = rig();
    song(&r);
    r.session.set_play_mode(SONG);
    let history = r.session.history_labels();
    r.session.seek(0, false);
    let place = (r.voices.start(), r.voices.region(), r.voices.end());
    r.session.select_track(1).unwrap();
    let first = r.session.patches()[0].id;
    r.session.select_patch(first).unwrap();
    assert_eq!(r.session.play_mode(), SONG);
    assert_eq!((r.voices.start(), r.voices.region(), r.voices.end()), place);
    assert_eq!(r.session.history_labels(), history);
}

/// An old session looped on the timeline sounds as its patterns did going
/// round: the same file with its clips drawn out past eight bars, and no loop
/// to jump at, is the baseline.
#[test]
fn an_old_session_under_loop_matches_its_patterns_going_round() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/format-2");
    for name in ["trip-hop-acid", "drums-layered", "long-and-off-grid"] {
        let render = |drawn_out: bool| {
            let r = Rig::new(48_000.0);
            r.session
                .open(format!("{fixtures}/{name}.shard").as_ref())
                .unwrap();
            if drawn_out {
                r.session.set_play_mode(SONG);
                let clips: Vec<_> = r
                    .session
                    .timeline()
                    .tracks
                    .iter()
                    .flat_map(|t| t.clips.iter().map(|c| c.id))
                    .collect();
                for clip in clips {
                    r.session
                        .edit_clips(&ClipEdit::Resize {
                            clip,
                            start: 0,
                            length: 9 * BAR_TICKS,
                        })
                        .unwrap();
                }
            } else {
                assert_eq!(r.session.play_mode(), TIMELINE_LOOP);
            }
            let seconds = 8.0 * 16.0 * 15.0 / r.session.tracker().tempo;
            r.render(48_000.0, seconds)
        };
        let (looped, straight) = (render(false), render(true));
        assert!(looped.iter().any(|s| s.abs() > 0.01), "{name}: silent");
        let first = looped.iter().zip(&straight).position(|(a, b)| a != b);
        assert_eq!(
            (looped.len(), first),
            (straight.len(), None),
            "{name}: differs from frame {:?}",
            first.map(|i| i / 2)
        );
    }
}

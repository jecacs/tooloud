//! W7: what a generation owes, and when it counts as hung.

use librecompose_audio_handoff::{Control, Mode, Output, Setup, Silence};

use crate::stage::{Effect, Plan, SAME_PERIOD, Stage, fixture, generation};

const MODES: [Mode; 2] = [SAME_PERIOD, Mode::OnePeriodLater];

/// A hang limit of 1,024 frames, and generation 1 attached with plan A.
fn watched(mode: Mode) -> Stage {
    let stage = Stage::new(Setup {
        hang_limit: 1_024,
        ..fixture(mode)
    });
    stage.world().attach(Plan::a());
    stage
}

fn hung(stage: &Stage) -> Option<u32> {
    let hung = stage.control(|control| control.hung());
    hung.map(|generation| generation.get())
}

#[test]
fn a_worker_that_holds_a_period_hangs_at_the_limit_and_its_successor_starts_anew() {
    let mut stage = Stage::new(Setup {
        slot_frames: 1_024,
        hang_limit: 9_600,
        ..fixture(SAME_PERIOD)
    });
    stage.world().attach(Plan::a());
    stage.world().effects.insert(4, Effect::Hangs);
    stage.world().effects.insert(15, Effect::Takes(2_000));
    for period in 0..14 {
        let expected = match period {
            0..4 => 0,
            _ => 1_024 * (period - 3),
        };
        let call = stage.play(1_024);
        assert_eq!(stage.owed(), expected, "period {period}");
        let is_hung = (period == 13).then_some(1);
        assert_eq!(hung(&stage), is_hung, "period {period}");
        let missed = call.sound() == Output::Silent(Silence::Missed);
        assert_eq!(missed, period >= 4, "period {period}");
    }
    assert_eq!(stage.owed(), 10_240);

    // The supervisor detaches the generation, kills the worker and has proof.
    assert_eq!(stage.control(Control::detach), Some(generation(1)));
    assert_eq!(hung(&stage), None);
    stage.world().bury(generation(1));
    let call = stage.play(1_024);
    assert_eq!(call.sound(), Output::Silent(Silence::NoWorker));
    assert_eq!(stage.counters().reclaimed, 1);

    stage.world().attach(Plan::b());
    let mut after = Vec::new();
    for _ in 15..18 {
        let call = stage.play(1_024);
        after.push((call.sound(), stage.owed(), hung(&stage)));
    }
    let missed = Output::Silent(Silence::Missed);
    let played = Output::Played {
        generation: generation(2),
        sequence: 17,
    };
    assert_eq!(
        after,
        [
            (missed, 1_024, None),
            (missed, 2_048, None),
            (played, 0, None),
        ]
    );
}

#[test]
fn a_new_generation_owes_nothing_before_its_first_period() {
    for mode in MODES {
        let mut stage = watched(mode);
        stage.world().looking = false;
        for _ in 0..4 {
            stage.play(256);
        }
        assert_eq!((stage.owed(), hung(&stage)), (1_024, Some(1)));
        // A replacement that nobody has offered a period to is not to blame.
        stage.world().attach(Plan::b());
        assert_eq!((stage.owed(), hung(&stage)), (0, None));
        stage.play(256);
        assert_eq!((stage.owed(), hung(&stage)), (256, None));
    }
}

#[test]
fn a_worker_that_never_looks_hangs_at_the_limit() {
    for mode in MODES {
        let mut stage = watched(mode);
        stage.world().looking = false;
        for (period, owed) in [256, 512, 768, 1_024, 1_280].into_iter().enumerate() {
            stage.play(256);
            assert_eq!(stage.owed(), owed, "{mode:?}, period {period}");
            assert_eq!(hung(&stage), (period >= 3).then_some(1));
        }
    }
}

#[test]
fn periods_that_are_not_offered_add_nothing() {
    for mode in MODES {
        let mut stage = watched(mode);
        for _ in 0..20 {
            stage.play(600);
            assert_eq!((stage.owed(), hung(&stage)), (0, None));
        }

        let mut stage = watched(mode);
        stage.world().looking = false;
        stage.play(256);
        for _ in 0..20 {
            stage.play(600);
            assert_eq!((stage.owed(), hung(&stage)), (256, None));
        }
    }
}

#[test]
fn a_generation_owes_nothing_for_the_slots_of_its_predecessors() {
    for mode in MODES {
        let mut stage = watched(mode);
        stage.world().effects.insert(0, Effect::Hangs);
        stage.world().effects.insert(1, Effect::Hangs);
        stage.play(256);
        stage.world().attach(Plan::b());
        stage.play(256);
        stage.world().attach(Plan::a());
        for _ in 0..20 {
            stage.play(256);
            assert_eq!((stage.owed(), hung(&stage)), (0, None));
        }
        assert_eq!(stage.counters().offered, 2);
    }
}

#[test]
fn a_late_result_of_a_predecessor_settles_nothing() {
    for mode in MODES {
        let mut stage = watched(mode);
        // The first worker comes back 600 frame times after period 0 began.
        stage.world().effects.insert(0, Effect::Takes(600));
        stage.world().effects.insert(1, Effect::Hangs);
        stage.play(256);
        stage.world().attach(Plan::b());
        for owed in [256, 512, 768, 1_024] {
            assert_eq!(hung(&stage), None);
            stage.play(256);
            assert_eq!(stage.owed(), owed, "{mode:?}");
        }
        assert_eq!((hung(&stage), stage.counters().stale), (Some(2), 1));
    }
}

#[test]
fn a_period_counts_for_the_worker_that_it_was_offered_to() {
    let mut stage = watched(SAME_PERIOD);
    stage.world().effects.insert(0, Effect::Hangs);
    // The callback waits for the first worker until 128.
    stage.world().cue(50, |world| {
        world.attach(Plan::b());
    });
    stage.play(256);
    assert_eq!((stage.owed(), hung(&stage)), (0, None));
    stage.world().looking = false;
    stage.play(256);
    assert_eq!((stage.owed(), hung(&stage)), (256, None));
}

#[test]
fn a_result_settles_even_if_one_of_a_predecessor_is_found_after_it() {
    let mut stage = watched(SAME_PERIOD);
    // Each of these periods goes to another worker. The second and the third
    // one come back between periods 3 and 4, the third one in the first slot.
    for (period, time) in [(0, 300), (1, 700), (2, 400)] {
        stage.world().effects.insert(period, Effect::Takes(time));
    }
    stage.world().effects.insert(4, Effect::Hangs);
    stage.play(256);
    stage.world().attach(Plan::b());
    stage.play(256);
    stage.world().attach(Plan::a());
    let owed = [2, 3, 4].map(|_| {
        stage.play(256);
        stage.owed()
    });
    assert_eq!(owed, [256, 512, 256]);
    let counters = stage.counters();
    assert_eq!((counters.late, counters.stale), (1, 2));
}

#[test]
fn a_late_result_settles_in_the_period_in_which_it_comes() {
    let mut stage = watched(SAME_PERIOD);
    // Period 0 comes back at 300 and period 1, from the other slot, at 556.
    // Each time the callback waits for the period after it.
    for period in [0, 1] {
        stage.world().effects.insert(period, Effect::Takes(300));
    }
    stage.play(256);
    stage.world().attach(Plan::b());
    stage.play(256);
    assert_eq!((stage.owed(), stage.counters().stale), (256, 1));
    assert!(matches!(stage.play(256).sound(), Output::Played { .. }));
    assert_eq!((stage.owed(), stage.counters().late), (0, 1));
}

#[test]
fn frames_that_the_device_lost_add_nothing() {
    let mut stage = watched(Mode::OnePeriodLater);
    stage.play(256);
    stage.play(256);
    assert_eq!(stage.owed(), 256);
    let call = stage.play_at(512 + 49_488, 256);
    assert_eq!(call.period().lost, 49_488);
    assert_eq!((stage.owed(), hung(&stage)), (256, None));

    let mut stage = watched(SAME_PERIOD);
    stage.world().looking = false;
    stage.play(256);
    stage.play_at(256 + 49_488, 256);
    assert_eq!((stage.owed(), hung(&stage)), (512, None));
}

#[test]
fn a_period_adds_at_most_the_length_of_a_slot() {
    for mode in MODES {
        let mut stage = watched(mode);
        stage.world().effects.insert(0, Effect::Takes(300));
        stage.play(256);
        assert_eq!(stage.owed(), 256);
        // It is not offered, but the worker still holds the period before.
        stage.play(5_000);
        assert_eq!((stage.owed(), hung(&stage)), (512, None), "{mode:?}");
        // Its result came during the long period and settles everything.
        stage.play(600);
        assert_eq!((stage.owed(), stage.counters().late), (0, 1), "{mode:?}");
    }
}

#[test]
fn a_late_result_settles_everything() {
    let mut stage = watched(SAME_PERIOD);
    stage.world().effects.insert(0, Effect::Takes(600));
    let owed: Vec<u64> = (0..4)
        .map(|_| {
            stage.play(256);
            stage.owed()
        })
        .collect();
    // The result comes at 600. Period 2 starts at 512 and waits until 640. The
    // worker takes it at 600 and would need until 664.
    assert_eq!(owed, [256, 512, 256, 0]);
    assert_eq!(stage.counters().late, 2);
}

#[test]
fn a_worker_that_is_always_late_does_not_hang() {
    for mode in MODES {
        let mut stage = watched(mode);
        for period in 0..200 {
            stage.world().effects.insert(period, Effect::Takes(400));
        }
        for _ in 0..200 {
            stage.play(256);
            assert_eq!(hung(&stage), None, "{mode:?}");
        }
        let counters = stage.counters();
        assert!(counters.late > 90, "{counters:?}");
        assert_eq!(counters.played, 0);
    }
}

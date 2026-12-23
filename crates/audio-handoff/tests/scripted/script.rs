//! The musician's request as a script: a take through a failing effect.
//!
//! “I record a guitar through an amp plug-in. If the plug-in stalls or dies in
//! the middle of a take, I want the whole take. And tell me exactly when my
//! monitor went silent.”

use std::ops::Range;

use librecompose_audio_handoff::{Control, Counters, Given, Mode, Output, Stop};

use crate::seat::Placement;
use crate::stage::{Call, Effect, Heard, Plan, Stage, fixture};

/// The take of the script.
pub const TAKE: u128 = 0x71;
/// The device presents so many periods of 256 frames.
pub const PERIODS: u64 = 32;

/// What everybody has at the end of the script.
pub struct Run {
    pub calls: Vec<Call>,
    pub heard: Vec<Heard>,
    pub counters: Counters,
    /// What generations 1 and 2 were given and completed.
    pub workers: Vec<(Vec<Given>, Vec<u64>)>,
}

impl Run {
    /// The frames for which the output was silent, in one range each. They
    /// follow from the reports alone.
    pub fn silent_stretches(&self) -> Vec<Range<u64>> {
        let mut stretches: Vec<Range<u64>> = Vec::new();
        for call in &self.calls {
            let period = call.period();
            if let Output::Played { .. } = period.output {
                continue;
            }
            let end = period.first + period.frames as u64;
            match stretches.last_mut() {
                Some(stretch) if stretch.end == period.first => stretch.end = end,
                _ => stretches.push(period.first..end),
            }
        }
        stretches
    }
}

/// Runs the script. Without workers the same take is recorded and nothing is
/// played.
pub fn run(placement: Placement, mode: Mode, with_workers: bool) -> Run {
    let mut stage = Stage::placed(fixture(mode), placement);
    stage.world().effects.extend([
        (10, Effect::Takes(200)),
        (14, Effect::Takes(560)),
        (
            20,
            Effect::Spoils {
                output: 1,
                frame: 100,
                bits: 0x7FC0_0000,
            },
        ),
        (22, Effect::Dies(32)),
    ]);
    let mut workers = Vec::new();
    let mut calls = Vec::new();
    for period in 0..PERIODS {
        // What happens between the period before and this one.
        match period {
            0 if with_workers => workers.push(stage.world().attach(Plan::a())),
            4 => stage.arm(TAKE, &[1, 2]),
            23 if with_workers => {
                let mut world = stage.world();
                assert_eq!(world.control(Control::detach), Some(workers[0]));
                world.bury(workers[0]);
            }
            25 if with_workers => workers.push(stage.world().attach(Plan::b())),
            30 => assert_eq!(stage.control(Control::stop), Ok(Stop::Ending)),
            _ => {}
        }
        calls.push(stage.play(256));
        stage.world().read_all();
    }
    stage.stop_device();
    let counters = stage.counters();
    let mut world = stage.world();
    world.read_all();
    let mut record = |generation| {
        let player = world.player(generation);
        (player.given.clone(), player.completed.clone())
    };
    let workers = workers.into_iter().map(&mut record).collect();
    Run {
        calls,
        heard: world.heard.clone(),
        counters,
        workers,
    }
}

//! Malformed compiled data is refused before a worker can take an offer.

use librecompose_audio_host::fixtures::first_plan;
use librecompose_audio_host::{
    Clip, DeviceFrame, Executor, FrameMap, PrepareError, Prepared, ProcessorState, ProjectFrame,
    Recipient, Source, SourceFrame,
};

#[test]
fn validates_version_targets_and_source_metadata_as_one_descriptor() {
    let mut plan = first_plan();
    plan.descriptor.version += 1;
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Descriptor);

    let mut plan = first_plan();
    plan.descriptor.session = 0;
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Descriptor);

    let mut plan = first_plan();
    plan.descriptor.targets[1].bus = 1;
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Targets);

    let mut plan = first_plan();
    plan.descriptor.targets[1] = plan.descriptor.targets[0];
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Targets);

    let mut plan = first_plan();
    plan.descriptor.sources.push(Source {
        id: 8,
        rate: 44_100,
        frames: 40,
    });
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Source);
}

#[test]
fn clip_intervals_must_fit_the_plan_and_the_immutable_source() {
    let mut plan = first_plan();
    plan.descriptor.sources.push(Source {
        id: 55,
        rate: 48_000,
        frames: 40,
    });
    let clip = Clip {
        source: 55,
        target: Recipient::First,
        at: ProjectFrame(2180),
        source_start: SourceFrame(20),
        frames: 20,
    };
    plan.clips.push(clip);
    assert!(Prepared::new(plan.clone()).is_ok());

    plan.clips[0].frames = 0;
    assert_eq!(Prepared::new(plan.clone()).unwrap_err(), PrepareError::Clip);
    plan.clips[0] = Clip {
        at: ProjectFrame(2181),
        ..clip
    };
    assert_eq!(Prepared::new(plan.clone()).unwrap_err(), PrepareError::Clip);
    plan.clips[0] = Clip {
        source_start: SourceFrame(21),
        ..clip
    };
    assert_eq!(Prepared::new(plan.clone()).unwrap_err(), PrepareError::Clip);
    plan.clips[0] = Clip {
        source_start: SourceFrame(u64::MAX),
        ..clip
    };
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Clip);
}

#[test]
fn preparation_refuses_implicit_jumps_and_impossible_sizes() {
    let mut plan = first_plan();
    let context = plan.contexts[0];
    plan.contexts.push(librecompose_audio_host::Context {
        at: ProjectFrame(1200),
        project: ProjectFrame(994),
        ..context
    });
    assert_eq!(
        Prepared::new(plan.clone()).unwrap_err(),
        PrepareError::Context
    );
    plan.contexts[1].jump = true;
    assert!(Prepared::new(plan).is_ok());

    let mut plan = first_plan();
    plan.config.period_capacity = 0;
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Capacity);

    let mut plan = first_plan();
    plan.end = plan.start;
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Range);
}

#[test]
fn checked_mapping_preserves_preroll_and_refuses_an_unrepresentable_exclusive_end() {
    let map = FrameMap {
        device: DeviceFrame(2500),
        project: ProjectFrame(0),
    };
    assert_eq!(map.to_project(DeviceFrame(2499)), Some(ProjectFrame(-1)));
    assert_eq!(map.to_device(ProjectFrame(-1)), Some(DeviceFrame(2499)));
    assert_eq!(map.to_device(ProjectFrame(-2501)), None);

    let plan = Prepared::new(first_plan()).unwrap();
    let map = FrameMap {
        device: DeviceFrame(u64::MAX - 1199),
        project: ProjectFrame(1000),
    };
    assert_eq!(
        Executor::new(plan, map, ProcessorState::default()).unwrap_err(),
        PrepareError::FrameMapping
    );
}

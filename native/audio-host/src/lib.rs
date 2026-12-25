//! Headless linear dispatch for a prepared passage.

mod executor;
pub mod fixtures;
pub mod lifecycle;
mod plan;

pub use executor::{Completed, Executor, ProcessError, ProcessorState, Readback, Trace};
pub use librecompose_project_core::Rational;
pub use plan::{
    Clip, Config, Context, Descriptor, DeviceFrame, Event, EventKind, FrameMap, Plan, PrepareError,
    Prepared, ProjectFrame, Recipient, Source, SourceFrame, Target, VERSION,
};

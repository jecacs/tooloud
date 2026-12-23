//! What the handoff of a device period needs beyond safe Rust.
//!
//! So far these are tests alone. The crate `librecompose-audio-handoff`
//! promises that a device thread never allocates. Counting that takes an
//! allocator, and an allocator takes `unsafe`, which the workspace forbids in
//! every other crate and in its tests. The tests here run the same handoff with
//! every side on a thread of its own and leave the order to the scheduler.

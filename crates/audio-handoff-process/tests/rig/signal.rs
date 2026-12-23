//! The dry signal and the plans of the effects.
//!
//! Both stay exact in an `f32` however long a run is, so a sample tells which
//! input, which frame and which generation it comes from.

/// The inputs of the synthetic device.
pub const INPUTS: usize = 6;
/// The outputs of the synthetic device.
pub const OUTPUTS: usize = 2;

/// Frames after which the dry signal starts over.
const TURN: u64 = 1 << 20;
/// Frames of one step of a plan.
const STEP: u64 = 1_000;

/// The dry sample of an input, counted from 0, at a frame: 8 × frame + input,
/// with inputs counted from 1. After 1,048,576 frames it starts over. It is
/// never zero.
pub fn dry(input: usize, frame: u64) -> f32 {
    ((frame % TURN) * 8 + input as u64 + 1) as f32
}

/// The plan of a generation: a table of steps, which a worker holds and in
/// which it finds its place by the frame. After the last step it starts over.
///
/// At every frame the gain differs from that of the 31 generations before and
/// after. All gains are powers of two, so a product is exact.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    steps: [f32; 32],
}

impl Plan {
    pub fn of(generation: u32) -> Self {
        let steps = std::array::from_fn(|step| {
            let turn = (u64::from(generation) + step as u64) % 32;
            let gain = 2.0_f32.powi(turn as i32 / 2 - 8);
            if turn.is_multiple_of(2) { gain } else { -gain }
        });
        Self { steps }
    }

    pub fn gain(&self, frame: u64) -> f32 {
        self.steps[(frame / STEP % 32) as usize]
    }
}

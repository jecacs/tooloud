//! A single-threaded entry point for the generated DSP continuity test.

#[cfg(all(unix, target_pointer_width = "64"))]
#[path = "../src/writer/dsp_continuity/protocol.rs"]
mod protocol;

#[cfg(all(unix, target_pointer_width = "64"))]
fn main() -> std::process::ExitCode {
    match run() {
        Ok(status) => status.into(),
        Err(error) => {
            eprintln!("synthetic DSP worker: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(all(unix, target_pointer_width = "64")))]
fn main() -> std::process::ExitCode {
    eprintln!("the DSP test helper requires 64-bit Unix");
    std::process::ExitCode::FAILURE
}

#[cfg(all(unix, target_pointer_width = "64"))]
fn run() -> Result<u8, Box<dyn std::error::Error>> {
    use std::thread;
    use std::time::Instant;

    use librecompose_audio_handoff::{Generation, Layout, Worker};
    use librecompose_audio_handoff_process::from_starter;

    use protocol::{COMPLETED, FRAMES, HELD, HELD_EXIT, POLL, READY, WAIT, time_left};

    let args: Vec<_> = std::env::args().skip(1).collect();
    let [role, generation, inputs, outputs, slots, slot_frames] = args.as_slice() else {
        return Err("this helper requires a role, generation and layout".into());
    };
    let (schedule, gain, exit_held) = match role.as_str() {
        "first" => (0..=1, -0.5, true),
        "successor" => (3..=5, -0.25, false),
        "interrupt" => (0..=1, -0.5, false),
        _ => return Err("unknown synthetic DSP role".into()),
    };
    let generation = Generation::new(generation.parse()?).ok_or("invalid generation")?;
    let layout = Layout::new(
        inputs.parse()?,
        outputs.parse()?,
        slots.parse()?,
        slot_frames.parse()?,
    )?;
    if layout.inputs() != 2 || layout.outputs() != 2 || layout.slot_frames() != FRAMES {
        return Err("unexpected synthetic DSP layout".into());
    }

    // Nothing above starts a thread. The adapter takes over stdin and stdout.
    let (region, line) = from_starter(layout)?;
    let mut worker = Worker::open(region, layout, generation)?;
    let generation = u64::from(generation.get());
    send(&line, [READY, generation, 0, 0, 0])?;
    for sequence in schedule {
        let deadline = Instant::now() + WAIT;
        let given = loop {
            let remaining = time_left(deadline)?;
            if let Some(given) = worker.take() {
                break given;
            }
            thread::sleep(POLL.min(remaining));
        };
        if (given.sequence, given.first, given.frames) != (sequence, 1_024 + 256 * sequence, FRAMES)
        {
            return Err(format!("unexpected offer: {given:?}").into());
        }
        if exit_held && sequence == 1 {
            send(
                &line,
                [
                    HELD,
                    generation,
                    given.sequence,
                    given.first,
                    given.frames as u64,
                ],
            )?;
            return Ok(HELD_EXIT);
        }
        for channel in 0..layout.outputs() {
            let mut samples = [0.0; FRAMES];
            worker.input(channel, &mut samples);
            for sample in &mut samples {
                *sample *= gain;
            }
            worker.output(channel, &samples);
        }
        if !worker.complete() {
            return Err("synthetic DSP completion was refused".into());
        }
        send(
            &line,
            [
                COMPLETED,
                generation,
                given.sequence,
                given.first,
                given.frames as u64,
            ],
        )?;
    }
    Ok(0)
}

#[cfg(all(unix, target_pointer_width = "64"))]
fn send(
    mut line: &std::os::unix::net::UnixStream,
    status: protocol::Status,
) -> std::io::Result<()> {
    use std::io::{self, Write};
    use std::time::Instant;

    let deadline = Instant::now() + protocol::WAIT;
    let mut bytes = [0; 40];
    for (place, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(status) {
        place.copy_from_slice(&word.to_le_bytes());
    }
    let mut remaining = bytes.as_slice();
    while !remaining.is_empty() {
        line.set_write_timeout(Some(protocol::time_left(deadline)?))?;
        match line.write(remaining) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
            Ok(count) => remaining = &remaining[count..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

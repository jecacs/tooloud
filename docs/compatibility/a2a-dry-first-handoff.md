# A2a evidence · The dry-first handoff of a device period

23 December 2026, [review corrections](#architecture-follow-up) on a local branch pending the owner’s decision · [Checkpoint](../development.md#current-checkpoint) · [Specification](../plan/audio.md#a2) · [Decision record](../adr/0007-device-period-handoff.md) · [Device periods](../architecture/09-audio-engine.md#execute-one-device-period) · [Recording](../architecture/10-recording-pipeline.md)

A musician says: “I record a guitar through an amp plug-in. If the plug-in stalls or dies in the middle of a take, I want the whole take. And tell me exactly when my monitor went silent.” A2a makes this true for a synthetic device and a synthetic effect. The callback marks its deadline at entry and captures the dry input before any processing. It offers a block to a worker and plays a matching, timely result or silence. Same-period monitoring waits up to its deadline. Delayed monitoring plays the preceding result without waiting. It reports which of the two it was, and why.

A2a is the first half of roadmap package A2. It proves the rules three times with the same code: in scripted time, with the worker on a thread, and with the worker in another process that gets killed. It qualifies no hardware. That is [G1](../development.md#qualification-gates).

## Revision and environment

| Field | Value |
|---|---|
| Base | `d1503f0`, 916 tests in each profile |
| Commits | `76968e2` in scripted time, `1dcb6c0` on threads, `e80ec43` in another process |
| Work | Claude Opus 5.6 in Claude Code as developer. Two separate Opus agents [reviewed](#independent-review) the result and checked the corrections. CLion MCP did not answer in time for most of the work, so most files were written from the shell and checked on disk. The corrections after the recheck went through it. |
| Platform and tools | CachyOS Linux 7.3.9, x86_64, AMD Ryzen 9 5950X. Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100. No dependency added. |
| Not run | macOS on Apple Silicon, a real audio device, a real plug-in, sanitizers. See [what did not run](#what-did-not-run). |

## What is real and what is a stand-in

| Real | Stand-in |
|---|---|
| The callback, the capture queue, the exchange, the lease and the hang rule, as the code that a native device layer will call | The device. It is a script, or a thread that waits for the time of its next period. |
| The mapping of one region into two processes, and the proof that a process is gone | The memory object. It is a mapped temporary file, which a hostile worker could shrink. |
| A worker process that is killed, hangs, aborts or exits halfway through a block | The effect. It multiplies two channels by a table of gains and fails when it is told to. |
| The end of a worker whose starter is gone | The supervisor. It is test code. A2b builds the real one. |
| The dry signal that the consumer receives, sample by sample | The writer. The consumer compares and stores nothing. A5a writes files. |

## The musician's request, step by step

`cargo run --release --locked --offline -p librecompose-audio-handoff --example walkthrough` prints one take through a failing effect in both modes, period by period. The device, each worker, the consumer and control have a thread of their own, and a script forces the order in which they act. Every run prints the same. A period has 256 frames, so period *p* starts at frame 256 × *p*.

| When | What happens | Same period | One period later |
|---|---|---|---|
| Before period 0 | Generation 1 attaches with a plan that turns the signal over | plays 0 | priming, then plays from period 1 |
| Between 3 and 4 | The take starts on inputs 1 and 2 | | |
| Period 10 | The effect needs 200 frame times | silent in 10 | plays in 11 |
| Period 14 | The effect needs 560 frame times | silent in 14 and 15 | silent in 15 and 16 |
| Period 20 | One sample of the block is NaN | silent in 20 | silent in 21 |
| Period 22 | The worker dies with the period | silent in 22 | silent in 23 |
| Between 22 and 23 | Control detaches generation 1 | silent in 23 and 24 | silent in 24 and 25 |
| Between 24 and 25 | Generation 2 attaches with a plan that doubles the signal | plays from 25 | plays from 26 |
| Between 29 and 30 | Control stops the take | | |

**The take** holds frames 1,024 to 7,679 of inputs 1 and 2 in one piece: 6,656 frames, no gap. It is the same, bit for bit, in both modes and in a third run without any worker.

**The silence** follows from the reports alone. In the same period it is frames 2,560–2,815, 3,584–4,095, 5,120–5,375 and 5,632–6,399. One period later it is 0–255, 3,840–4,351, 5,376–5,631 and 5,888–6,655. Both are 1,792 frames.

Period 10 shows what the second mode buys. 200 frame times miss the deadline at half a period and are in time one period later. Period 16 shows why there are two slots. The late worker gives period 14 back during period 16, takes the offer of 16 at once and is still in time.

## Who owns which rule

The safe crate [`librecompose-audio-handoff`](../../crates/audio-handoff/src/lib.rs) holds every rule. The crate [`librecompose-audio-handoff-process`](../../crates/audio-handoff-process/src/lib.rs) adds what only makes sense between processes. Neither knows the project core, and the core does not know them.

| Module | Rule |
|---|---|
| [`callback.rs`](../../crates/audio-handoff/src/callback.rs) | One call for each period. The dry copy comes first, the whole output is written, and every call reports. The fallback is decided here, in one function. |
| [`capture.rs`](../../crates/audio-handoff/src/capture.rs) | The take. Every frame once, whole periods only, gaps with their first frame and length, the lease, and an end that reaches the consumer across a full queue. |
| [`exchange.rs`](../../crates/audio-handoff/src/exchange.rs) | One offer in each period, what may play, and what becomes of late, stale and untaken offers |
| [`slot.rs`](../../crates/audio-handoff/src/slot.rs) | Who has a slot. The one word that says it, and every way in which it may change |
| [`region.rs`](../../crates/audio-handoff/src/region.rs) | The layout of the shared memory, with a version |
| [`hang.rs`](../../crates/audio-handoff/src/hang.rs) | The hang rule, as one pure function |
| [`control.rs`](../../crates/audio-handoff/src/control.rs) | Takes and their lease, generations, and the proof that a worker is gone |
| [`worker.rs`](../../crates/audio-handoff/src/worker.rs) | The side of the effect |
| [`setup.rs`](../../crates/audio-handoff/src/setup.rs) | Checks and bounds every size before anything is allocated |
| [`mapping.rs`](../../crates/audio-handoff-process/src/mapping.rs) | The region in a file that two processes map |
| [`process.rs`](../../crates/audio-handoff-process/src/process.rs) | Starts a worker process, kills it, reaps it and vouches for its end. In the worker, ends it when its starter is gone |

### The rules in short

- **A take loses nothing that the queue has room for.** Only the deadline observation precedes input validation. The callback captures dry input before reading processed samples, consuming a result or offering a new block. A period is admitted whole or not at all, and what is missing is a gap that the consumer can state.
- **A block plays only if** the current worker made it for exactly this period, it was found before the deadline, it is as long as the period that plays it and every sample is finite. The generation observed by the acceptance check must still match. Returned slot ownership protects the samples through the copy.
- **A slot comes back only with proof.** The worker gave it back, its thread was joined or its process was reaped. A timeout is no proof. While workers hold every slot, nothing is offered.
- **A take without control ends.** Each renewal allows at most the prepared lease from the next frame on. A take that ran out cannot be revived.
- **A worker hangs** when the periods that it left without an answer add up to the limit. A new worker owes nothing for the one before.

## The interfaces for the next packages

**A3 and A2b stand at the worker.** A worker opens the region with its layout and its generation, takes a period and learns its number, first frame, length and the frames that passed it by. It reads inputs, writes outputs and completes the period. A new version of the layout can add events and the playhead. What wakes the two sides stays behind [`Pace`](../../crates/audio-handoff/src/pace.rs), and where the memory comes from stays behind [`Region`](../../crates/audio-handoff/src/region.rs).

**A5a stands at the consumer.** Before the first sample it learns the identity of the take, the epoch and its rate, the selected inputs and the first frame. Then come numbered frames in order, gaps, and the end with its reason. It releases the take when it is done, and only then can the next one be armed. The lease and the size of the queue are fixed at the preparation.

| Side | Operations |
|---|---|
| Preparation | `Setup::layout`, `Setup::prepare`, which refuses a region that was used before, `SharedRegion::new`, `Layout::new` and its sizes |
| Device | `Callback::period`, which returns a `Report` |
| Control | `Control::arm`, `renew`, `stop`, `position`, `enlist`, `open_worker`, `attach`, `detach`, `reclaim`, `owed`, `hung`, `counters`, `close`. The proof is `Gone::returned`, `Gone::joined` or `Gone::vouched`. |
| Consumer | `Consumer::read`, `Consumer::release` |
| Worker | `Worker::open`, `generation`, `take`, `input`, `output`, `complete` |
| Seams | `Pace` with the implementation `Polling`, `Region` with `Word` and `Sample` |
| Between processes | `RegionFile::create`, `RegionFile::map`, `WorkerProcess::start`, `generation`, `line`, `kill`, `reap`, and `from_starter` in the worker. A failed first spawn returns `StartError::NotStarted` with proof. A repeated attempt returns `StartError::Unavailable` without proof. |

## Why a sample that one side reads was written completely

The writer of a block stores all its samples and then the word of the slot. The reader loads that word, compares it with the one value it expects, and only then loads the samples. Every access to such a word is sequentially consistent, so it also has the release and the acquire that this needs. What was written before the word was stored is there for whoever reads that value. The capture queue works the same way: the callback stores the samples of a period and then the length of the queue.

A worker that breaks this order garbles the sound that plays, and nothing else. As long as it lives it can do so with the block of its successor too. The callback copies each sample once and examines its copy, so what it found finite is what plays.

This is an argument about the memory model of Rust. The [walks](#every-order-of-steps) fail if any access to a word is weaker than that, but no test here can show that the argument is right. It was not observed on Apple Silicon, which reorders more than x86-64. With the strongest ordering, the whole [round trip](#measurements) of a period of 64 frames to a process and back takes 1.38 µs in the median.

## How a reader can tell that the callback never waits, allocates or panics

| Claim | What holds it |
|---|---|
| It allocates and frees nothing | No lint sees that. A [counting allocator](../../crates/audio-handoff-process/tests/rig/counting.rs) and [`allocations.rs`](../../crates/audio-handoff-process/tests/allocations.rs), which count every outcome of a period in both modes. The free runs count the thread of the device from its first period to its last and every worker from taking a period to completing it. |
| It takes no lock and opens no file | The [compiled code](#the-compiled-code), which calls nothing that could. While the code is written, [`clippy.toml`](../../crates/audio-handoff/clippy.toml) helps: it names the usual types and functions that do, and the [crate](../../crates/audio-handoff/src/lib.rs) denies them everywhere outside its tests. Such a list is never complete. |
| It cannot panic | The same crate denies indexing, unwrapping, unchecked arithmetic, panicking macros and the methods of slices and vectors that `clippy.toml` names. The lints do not see any other method that panics for some arguments. One is in use, which cuts chunks, and the comment in [`callback.rs`](../../crates/audio-handoff/src/callback.rs) says why its argument is never zero. The [compiled code](#the-compiled-code) is checked as well. |
| It never waits past the deadline | In the free runs the clock itself fails the test if the callback waits after it has read that the deadline came, or waits at all one period later. |
| Its work is bounded | The loops run over the channels and frames of the period and over the slots, at most 64. Every bound comes from its own memory. |

The lints cover the whole crate, also what never runs on the thread of the device, because nothing in it needs an exception.

### The compiled code

The lints read the source. [`cannot_panic`](../../crates/audio-handoff-process/examples/cannot_panic.rs) asks the optimizer. It puts a guard around the callback and around a worker's period, and it links only if no panic can reach the guard:

```sh
CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
    cargo run --release --locked --offline -p librecompose-audio-handoff-process \
    --features panic-proof --example cannot_panic
objdump -dC target/release/examples/cannot_panic |
    sed -n '/<cannot_panic::period>:/,/^$/p; /::exchange::Exchange>.*>:$/,/^$/p' | grep -E 'call|memset'
```

It links. An index planted into the capture queue makes it fail. The second command shows what the compiled callback calls: four functions of its own crate and `memset`, also through a register, and those four call nothing. So nothing there allocates, takes a lock or opens a file, whatever the input. The program brings a clock of its own. With `Polling` it does not link. The standard library panics if the system cannot tell the time, and the optimizer cannot rule out a panic where it subtracts one time from another. Both lie behind the seam.

## Tests

These counts, walk sizes and mutation results describe the original submission at `6d56bb7`.

| | At the start | With A2a |
|---|---:|---:|
| Tests in each profile | 916 | 1054 |

These are 83 unit tests, 948 acceptance tests, 14 documentation examples and 9 compile-fail examples. A2a adds 138: 94 scripted tests, 32 tests of the process crate, 11 inside the two crates and one documentation example. Four more, the long walks, are ignored and run on demand.

| File | Tests | What it covers |
|---|---:|---|
| [`walkthrough.rs`](../../crates/audio-handoff/tests/scripted/walkthrough.rs) | 6 | The tables above in both modes, in scripted time and with four threads in a forced order |
| [`take.rs`](../../crates/audio-handoff/tests/scripted/take.rs) | 26 | The dry path: full queue, lost frames, varying lengths, bits, selected inputs, lease, stop, end |
| [`exchange.rs`](../../crates/audio-handoff/tests/scripted/exchange.rs) | 32 | The wet path: deadlines to one reading, both modes, generations, slots, the reasons of silence |
| [`hang.rs`](../../crates/audio-handoff/tests/scripted/hang.rs) | 13 | The hang rule, and what does not count |
| [`hostile.rs`](../../crates/audio-handoff/tests/scripted/hostile.rs) | 5 | A worker that writes anything anywhere in the region |
| [`preparation.rs`](../../crates/audio-handoff/tests/scripted/preparation.rs) | 8 | Every size that is refused before anything is allocated, the largest that are not, and a region that was used before |
| [`worker.rs`](../../crates/audio-handoff/tests/scripted/worker.rs) | 4 | The worker's side |
| Inside the crate | 7 | The hang rule as a function, and the walks below. The four long ones run on demand. |
| [`allocations.rs`](../../crates/audio-handoff-process/tests/allocations.rs) | 4 | No outcome allocates |
| [`threads.rs`](../../crates/audio-handoff-process/tests/threads.rs) | 4 | The free order on threads, a hung thread, and a crash that takes everything with it |
| [`processes.rs`](../../crates/audio-handoff-process/tests/processes.rs) | 4 | The free order with worker processes that get killed, and hostile workers |
| [`worker_ends.rs`](../../crates/audio-handoff-process/tests/worker_ends.rs) | 14 | Each way in which a worker process can end, a foreign region, the proof and its absence, no orphan |
| [`starts.rs`](../../crates/audio-handoff-process/tests/starts.rs) | 2 | Failed starts and starts from several threads leave nothing behind |
| [`mapping.rs`](../../crates/audio-handoff-process/tests/mapping.rs) and inside the crate | 8 | Two mappings are one memory and give all of it back, where the samples lie, and a file without a name |

No test asserts a duration. Each one forces the order itself or asserts what holds in every order. The tests of both crates also passed three times in a row while 48 busy loops loaded the 32 logical cores:

```sh
bash <<'CHECK'
set -eu
workers=()
cleanup() {
    for pid in "${workers[@]}"; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
for ((i = 0; i < 48; i++)); do
    sh -c 'while :; do :; done' &
    workers+=("$!")
done
for i in 1 2 3; do
    cargo test --release --locked --offline -p librecompose-audio-handoff -p librecompose-audio-handoff-process
done
CHECK
```

What holds in every order also holds when next to nothing plays. Under that load the free runs of `threads.rs` and `processes.rs` played between 0 and 2,584 of their 5,000 periods. With `-- --nocapture` they say how often each outcome occurred.

### Every order of steps

Two walks go through every order in which the steps of several sides can fall, and check the rules in each state. Both drive the code that ships. In the tests the atomic words and samples are a type that stops before each access, and [`walk.rs`](../../crates/audio-handoff/src/walk.rs) lets every side go on from there. Beside the memory a walk keeps what really happened, and it checks the rules against that. Where a rule goes by a word all the same, for example by the attached generation, the walk checks every write to this word.

- **The [wet path](../../crates/audio-handoff/src/exchange/walk.rs)**: the callback, a worker, its replacement and the supervisor. It checks what plays, who has a slot and what a generation owes. The bounds are two slots, two workers, periods of one frame with one input and two outputs, and three periods in the same period or four one period later. A worker may stop for good at any point, and a deadline may pass at any moment.
- **The [dry path](../../crates/audio-handoff/src/capture/walk.rs)**: the device, control and the consumer. The device presents four periods and stops, and the consumer reads whenever it likes. In the walk of the takes control arms and stops up to two takes on a queue of two frames. In the walk of the lease it arms up to twice, renews up to twice and stops up to once. There the lease has four frames, the queue three, the periods one or two, and the device loses two frames.

| Walk | In every test run | Every single step, on demand |
|---|---:|---:|
| Wet path, same period | 2,241,532 states | 12,253,839 states |
| Wet path, one period later | 688,346 states | 4,930,699 states |
| Dry path, takes | 111,765 states | 569,113 states |
| Dry path, lease | 575,722 states | 3,068,445 states |

No state breaks a rule. The short walks take 1.6 seconds in a debug build, because the workspace compiles this one crate with `opt-level = 1` there. They leave out orders that differ in nothing a rule could notice, for example when a side touches a slot that is its own. The long walks leave out nothing and take 9.7 seconds:

```sh
cargo test --release --locked --offline -p librecompose-audio-handoff --lib -- --ignored --nocapture
```

The walks know orders of whole steps. They say nothing about weak memory.

### Deliberate breaks

507 breaks were planted, one at a time, each in a copy of the source: 188 by the developer and 319 by the two reviewers, some of them the same mistake. A test notices 492. The table shows who noticed those of the developer. Fourteen of all of them show as a test that does not end, because no test asserts a duration.

| Breaks of the developer | Planted | Noticed by |
|---|---:|---|
| Orders of steps on the wet path | 26 | The short walk of the wet path alone |
| Orders of steps on the dry path | 33 | The short walk of the dry path alone |
| Every other rule | 69 | The scripted tests alone |
| Memory, preparation and hung threads | 19 | `allocations.rs` and `threads.rs` |
| Files, processes and their end | 17 | The other tests of the process crate |
| What the [recheck](#the-recheck) had found without a test, and the like | 24 | The short walks and the scripted tests, 23 of them |

The program that plants them is not in the repository. To repeat one, make the change and run the tests of the two crates. The next table has at least one break for each rule. The thirteen in bold were required.

| Rule | Break | Noticed by |
|---|---|---|
| Dry first | The input goes to capture after the exchange | `the_consumer_reads_a_period_while_the_callback_still_waits` |
| Every frame once | A sample goes through arithmetic | `bits_of_the_dry_signal_arrive_unchanged` |
| | The consumer gives room back before it has copied the frames | The walk of the dry path |
| | **A dropped period leaves no gap** | `a_full_queue_drops_whole_periods_and_the_gap_can_be_stated` |
| Bounded queue | **A period is admitted one frame over the capacity** | `a_period_one_frame_over_the_room_is_not_admitted` |
| The device numbers the frames | A position behind the expected one is accepted | `frames_that_the_device_lost_are_a_gap_and_no_frame_comes_twice` |
| A take | **The end is lost on a full queue** | `the_end_reaches_the_consumer_across_a_full_queue` |
| | The end is announced before its frame and its reason are stored | The walk of the dry path |
| | A stop does not look whether the take has just ended | The walk of the dry path |
| | **An unselected input is copied** | `only_the_selected_inputs_are_copied` |
| The lease | **A period that ends after the lease is admitted** | `a_take_ends_when_control_is_lost` |
| One offer | A period longer than a slot is offered | `a_period_longer_than_a_slot_is_recorded_and_not_offered` |
| What may play | **A block of the period before plays** | The walk of the wet path |
| | **A block of an older generation plays** | The walk of the wet path |
| | **The last sample is not checked for finiteness** | `a_block_with_one_sample_that_is_not_finite_does_not_play` |
| | One reading of a sample is checked and another one plays | The walk of the wet path |
| Late never plays | A result is taken at its deadline | `a_result_plays_up_to_one_reading_before_its_deadline` |
| One owner of a slot | **A slot is used again although the withdrawal failed** | The walk of the wet path |
| | **The slot of a hung thread is used again after a timeout** | The walk of the wet path, `a_hung_thread_keeps_its_slot_for_good` |
| Untaken offers | An untaken offer is not withdrawn | The walk of the wet path |
| Generations | **A new worker takes the offer of its predecessor** | The walk of the wet path |
| Memory ordering | A word is loaded or stored with a weaker ordering | The walks, which insist on the strongest one |
| One epoch | A region is prepared a second time | `a_region_serves_one_epoch` |
| The hang rule | **What a generation owes survives its replacement** | `a_worker_that_holds_a_period_hangs_at_the_limit_and_its_successor_starts_anew` |
| | **A period without an offer adds to what a generation owes** | `periods_that_are_not_offered_add_nothing` |
| Hostile memory | The callback reads the length back from the region | `a_position_and_a_length_that_a_worker_changes_are_never_read_back` |
| | The header is not written again for the next worker | `a_worker_plays_after_a_noisy_one_wrote_over_everything` |
| Every call reports | A played period counts its frames as silent | The walkthrough |
| No allocation | One of 16 outcomes allocates | `in_the_same_period_no_outcome_allocates`, `one_period_later_no_outcome_allocates` |
| One wait, never past the deadline | The callback waits once more when the deadline has come | `in_the_same_period_everything_adds_up_in_any_order` between processes |
| Preparation and stop | The preparation allocates before it refuses | `a_refused_preparation_allocates_nothing` |
| | The endpoint waits for a hung worker when it goes back | `a_hung_thread_is_not_waited_for_and_keeps_its_slot_for_good` |
| Proof before reuse | The proof does not wait for the end of the process | `the_proof_comes_only_when_the_process_is_gone` |
| | A proof is given although the system did not confirm the end | `without_word_of_the_end_there_is_no_proof` |
| Starts | Two threads start workers at once | `a_line_ends_with_its_worker_while_others_are_started` |
| | A start leaves a descriptor open | `no_start_leaves_anything_behind` |
| A foreign region | A worker attaches to another version of the layout | `a_worker_does_not_attach_to_a_foreign_region` |
| | The worker keeps the file of the region open | Every test with a worker process |
| No orphan | A worker does not care when its starter is gone | `no_worker_outlives_its_starter`, which then does not end |
| | A worker whose starter is gone ends in an orderly way | `a_worker_ends_with_its_line_whatever_the_effect_does` |

Fifteen go unnoticed. One was no change, because the compiler removed it. Nine change an order, leave out one of two looks or touch a case that cannot occur, and no rule depends on that. One is about how macOS makes the line to a worker and cannot show on Linux. The other four need something that no test here can bring about or see:

- whether the pages of a mapped region were touched before the first period,
- an error on the line to the starter that is not its end,
- a signal that interrupts the thread which reads this line,
- a standard output that is no line at all. Such a worker ends a moment later all the same.

### Commands

From the application root, on the settled tree:

| Command | Result |
|---|---|
| `./scripts/doctor.sh` | The Rust tools are there. CMake, Ninja and WebKitGTK are missing and not needed here. |
| `./scripts/check.sh` | Formatting, Clippy without a warning, 1054 tests in debug |
| `cargo test --workspace --locked --offline --release` | 1054 tests |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items` | No warning |
| `git diff --check` | Clean |
| [`cannot_panic`](#the-compiled-code) | It links |
| The [walkthrough](#the-musicians-request-step-by-step) | The tables above |
| The [long walks](#every-order-of-steps) | No state breaks a rule, 10 seconds |
| The [fault run](#the-fault-run-and-the-long-run) | As expected at each length, 44 seconds |
| The [long run](#the-fault-run-and-the-long-run) | 10,409 workers gone, every take whole, 4 seconds |
| The [measurements](#measurements) | Three tables, four and a half minutes |

## Measurements

The timing tables and original fault and long runs below describe the initial implementation at `6d56bb7`. Keep them separate from measurements of the corrected implementation.

```sh
cargo run --release --locked --offline -p librecompose-audio-handoff-process --example measure -- 6 3
```

Recorded on 23 December 2026 on the machine [above](#revision-and-environment), four and a half minutes at 48,000 Hz with six inputs and two outputs. An ordinary desktop session went on beside it. The load average was 2.20 at the end, and at the start still 11.47 from tests that had ended 75 seconds before. The device is a thread that waits for the time of its next period. Everything runs under the default scheduling with the processor governor `powersave`. **Nobody wakes anybody: both sides poll and yield between two looks.** The region of a process is a mapped file in `/tmp`, which is a `tmpfs`. No figure stands for a real device or a real plug-in.

**What the callback costs by itself**, in microseconds. It copies six inputs to a take. In the lines “silence” nothing is offered, because the slots are too short. In the lines “exchange” it also checks and plays the block that a process made of the period before and offers its own, in the mode “one period later”, where it never waits.

| Frames | | Periods | Median | 90 % | 99 % | Longest |
|---:|---|---:|---:|---:|---:|---:|
| 64 | Take, silence | 4,500 | 1.25 | 2.00 | 28.60 | 140.88 |
| 64 | Take, exchange | 4,499 | 1.91 | 2.84 | 23.22 | 385.35 |
| 128 | Take, silence | 2,250 | 2.04 | 3.04 | 37.04 | 142.78 |
| 128 | Take, exchange | 2,249 | 3.23 | 4.85 | 30.70 | 144.15 |
| 256 | Take, silence | 1,125 | 3.11 | 5.49 | 42.85 | 404.81 |
| 256 | Take, exchange | 1,124 | 5.83 | 8.70 | 81.17 | 243.50 |
| 1,024 | Take, silence | 1,125 | 9.98 | 19.58 | 71.98 | 298.12 |
| 1,024 | Take, exchange | 1,124 | 20.21 | 29.79 | 105.58 | 289.68 |

**The round trip**, in microseconds: from the offer until the callback finds the result in the same period. The effect only multiplies two channels by its plan. The budget is 90 %, and no period was missed.

| Frames | | Periods | Median | 90 % | 99 % | Longest |
|---:|---|---:|---:|---:|---:|---:|
| 64 | Thread | 4,500 | 1.40 | 2.03 | 5.98 | 478.38 |
| 128 | Thread | 2,250 | 1.52 | 2.18 | 11.74 | 450.07 |
| 256 | Thread | 1,125 | 2.88 | 3.55 | 24.55 | 79.92 |
| 1,024 | Thread | 1,125 | 7.70 | 11.36 | 28.51 | 82.30 |
| 64 | Process | 4,500 | 1.38 | 1.83 | 9.01 | 182.06 |
| 128 | Process | 2,250 | 2.04 | 2.79 | 15.15 | 1126.98 |
| 256 | Process | 1,125 | 2.70 | 3.52 | 18.10 | 54.20 |
| 1,024 | Process | 1,125 | 7.74 | 9.19 | 29.22 | 76.24 |

**Missed periods**, with the worker in a process. The load is the time that the effect works on each period, in percent of the period.

| Frames | Load | Periods | Budget 50 % | Budget 70 % | Budget 85 % | One period later |
|---:|---:|---:|---:|---:|---:|---:|
| 64 | 0 % | 2,250 | 0 | 0 | 0 | 0 |
| 64 | 25 % | 2,250 | 0 | 1 | 0 | 0 |
| 64 | 50 % | 2,250 | 2,250 | 3 | 1 | 0 |
| 64 | 75 % | 2,250 | 2,250 | 2,250 | 5 | 0 |
| 256 | 0 % | 562 | 0 | 0 | 0 | 0 |
| 256 | 25 % | 562 | 0 | 0 | 0 | 0 |
| 256 | 50 % | 562 | 562 | 0 | 0 | 0 |
| 256 | 75 % | 562 | 562 | 562 | 0 | 0 |

A percentile stands here only if at least ten periods lie above it, so there is none above the 99th.

- **A process costs about as much as a thread in the median**, because both sides poll and no scheduler has to wake anybody. The largest difference is 0.52 µs, at 128 frames. The price is a busy core for each worker. With a real wake-up the figures will differ, and G1 measures that.
- **The callback itself is small.** With the exchange its median is 0.14 % of a period of 64 frames and 0.09 % of one of 1,024.
- **The cause of the rare long times was not isolated.** One round trip of 128 frames took 1,127 µs, where the median is 2.04 µs. Nothing here has a realtime priority.
- **Periods are missed when load and round trip no longer fit into the budget.** A load of 50 % misses every period at a budget of 50 % and next to none at 70 %. One period later there is room for 75 %.

## The fault run and the long run

**The fault run** records a take of all six inputs for 11 seconds at each length of a period, in the mode “same period” with a budget of half a period. The worker process is killed after 2 seconds, hangs after 4, stalls for 50 ms after 7 and is killed after 9. The hang limit is 9,600 frames, 200 ms.

```sh
cargo run --release --locked --offline -p librecompose-audio-handoff-process --example fault_run
```

| Frames | Periods played | Frames of the take | Silent at the kills | At the hang | At the stall | Elsewhere | From supervisor observation or action to next playback |
|---:|---:|---:|---:|---:|---:|---:|---|
| 64 | 8,060 of 8,250 | 528,000 of 528,000 | 0 | 201.3 ms | 50.7 ms | 1.3 ms | 1.3 ms, 1.9 ms, 1.3 ms |
| 128 | 4,031 of 4,125 | 528,000 of 528,000 | 0 | 200.0 ms | 50.7 ms | 0 | 2.6 ms, 1.3 ms, 2.6 ms |
| 256 | 2,016 of 2,063 | 528,128 of 528,128 | 0 | 202.7 ms | 48.0 ms | 0 | 5.3 ms, 2.6 ms, 5.3 ms |
| 1,024 | 504 of 516 | 528,384 of 528,384 | 0 | 213.3 ms | 42.7 ms | 0 | 21.3 ms, 10.6 ms, 21.3 ms |

At every length the take has each frame that the device presented and no gap, every block that played belongs to its offer, and there were three replacements, one of them by the hang rule. The silence at the hang is the hang limit and the silence at the stall is the stall, each to the next whole period. “Elsewhere” is a single period without a planned fault. Its block came late, and half a period of 64 frames is only 0.67 ms.

These original figures start when the supervisor decides to end a worker or observes an exit. They end at the start of the next callback reporting playback, regardless of generation. They do not measure worker readiness or guarantee a maximum outage. A real plug-in can have a different startup cost.

**The long run** lets workers die at seeded random moments, in eight runs side by side with one take each. A period lasts 150 µs, whatever its length, to get many deaths in a short time. Workers are killed from outside. At seeded periods they also exit halfway through a block, hang, lag or return a NaN.

```sh
cargo run --release --locked --offline -p librecompose-audio-handoff-process --example long_run -- 1300 1
```

| Mode | Frames | Periods | Played | Killed | Hung | Ended by itself | Replaced |
|---|---:|---:|---:|---:|---:|---:|---:|
| Same period | 64 | 27,223 | 14,590 | 939 | 12 | 85 | 265 |
| Same period | 128 | 27,686 | 14,709 | 932 | 21 | 83 | 265 |
| Same period | 256 | 27,268 | 14,303 | 940 | 18 | 90 | 253 |
| Same period | 1,024 | 27,025 | 12,643 | 954 | 17 | 80 | 250 |
| One period later | 64 | 27,791 | 17,139 | 956 | 18 | 72 | 256 |
| One period later | 128 | 26,863 | 16,295 | 941 | 16 | 84 | 260 |
| One period later | 256 | 27,651 | 16,968 | 930 | 14 | 84 | 273 |
| One period later | 1,024 | 27,269 | 16,103 | 949 | 12 | 82 | 258 |

10,409 workers were gone after about four seconds with seed 1. At the end of each run the program compared what the device, the consumer, control and every worker had written down, and all of it agreed:

- Every take is whole and bit for bit the dry signal, and it ended for a reason that control or the device gave.
- Every block that played was made by the worker and for the period that its report names, and that worker had completed it.
- The counters say what the reports say, and every offer is accounted for.
- Every worker was given each period at most once and in order, and it saw what had passed it by.

The same holds for the seeds 2 and 3. “Replaced” counts workers that nothing was wrong with, and the one that was left at the end. They were killed too.

Some things this comparison cannot tell. A worker that is killed may leave its last period out of its book. The offers that did not play are only counted together, so the run cannot tell a late result from a stale, a withdrawn or a reclaimed one. The scripted tests check each of these counters by itself. How a worker ended is only in the notes of the test supervisor, and nothing else confirms the columns “Killed”, “Hung” and “Ended by itself”.

**Nothing stays behind.** Three times a long run was frozen and then killed with `kill -9`. It had 10, 9 and 8 child processes, dead ones that nobody had reaped yet among them, and two tenths of a second later there was none.

```sh
target/release/examples/long_run 3000 1 > /dev/null & run=$!
sleep 0.5; kill -STOP $run; sleep 0.2; pgrep -P $run | wc -l
kill -9 $run; sleep 0.2; pgrep -f examples/long_run | wc -l
```

## Independent review

Two agents reviewed the four local commits before the corrections below. One had the safe crate, the other the process crate, this page and the other documents. Each had the assignment and a clone of its own, and neither saw the other's report. Both said “accept with fixes”. In the first row the handoff itself broke a rule. They found one more way to that, which needs two workers with the same generation. The documentation of `Worker::open` rules that out.

| Found | What was done |
|---|---|
| A region that is prepared again while an old worker still holds a slot plays the old block as one of the new worker | `prepare` refuses memory that was used before |
| One test failed in 5 of 1,000 runs, and in 34 of 1,000 when five ran side by side. A process that another thread is starting has a copy of the worker's line for a moment, so the line ends too late. | One thread at a time starts a worker. A new test starts and kills workers from eight threads. It failed in 200 of 200 runs without the change and in none of 200 with it. |
| What the starter writes to the line gets lost, because a thread of the worker reads it too | The documentation says that the line has one direction, and a test lets the starter speak |
| 24 of 152 and 19 of 83 breaks that change something went unnoticed. Most were orders of steps on the dry path, sizes and starts. The short walk of the wet path missed three more that the long one noticed. | A walk of the dry path, a stricter short walk of the wet path and 18 more tests |
| “A worker garbles its own sound” said too little. It can garble what its successor plays. | Corrected here, in the decision record, in the architecture and in the crate |
| The comparison at the end of a run covered less than this page said | It covers more, and [this page](#the-fault-run-and-the-long-run) says what it cannot tell |
| A start that failed gave no proof back. A program that ignores `SIGCHLD` never gets one. | `NotStarted` has the proof. The other case is documented and has a test. |
| Sentences about memory ordering and sanitizers, a commit and a figure were wrong | Corrected |

### The recheck

The corrections went back to the same two agents. Both found all of their points closed and no defect in the code that ships. The reviewer of the safe crate planted their own breaks again. The tests of this crate alone notice every one: 153 now, because two took the place of one that no longer fitted. Walks with larger bounds, up to 9,492,696 states, broke no rule. Both said “accept with fixes” once more, because of tests and sentences:

| Found | What was done |
|---|---|
| The new test of an ignored `SIGCHLD` passed only where `/bin/sh` is Bash. Other shells do not hand this one signal on as ignored, so the test would fail on Debian and Ubuntu. | The test starts `bash`, which the project needs anyway. It now passes where `/bin/sh` is zsh, which it did not before. |
| The walk of the wet path had one output, did not check the hang rule and believed what control writes as the attached generation. The tests of the safe crate missed a break of each kind. | The walk has two outputs, checks the hang rule and checks every write to that word. The walk of the dry path checks the writes to its words in the same way. |
| Of 437 systematic small changes to the safe crate, which are not among the [breaks above](#deliberate-breaks), its own tests missed twelve in ten places that looked as if they matter | Nine more scripted tests and the walks cover nine of the places. In the tenth the change has no effect, because the next look in the same period does the same. |
| A test missed a proof that itself ends a living worker in 57 of 200 runs | Another worker now starts and ends in between, and the test does this four times. It missed none of 1,000 runs beside 32 busy loops. |
| This page said too much about the lints, the clock of the standard library and the walks, and counted the breaks of the reviewers wrongly | Corrected |

In a third, narrow round both looked at these corrections as well. Neither had an objection to the code or the tests, and they corrected three sentences here. One of them still saw the test of the living worker miss once in 3,600 runs. That is why it now does everything four times. The developer alone has checked this change and the three sentences.

## Architecture follow-up

The original four commits ending at `6d56bb7` passed 1,054 tests per profile on Linux. Independent cases found behaviors that the original checks allowed.

| Case | Correction and regression |
|---|---|
| A worker completed during the next callback's dry copy. The delayed monitor played it. | A single read of the previous ownership word fixes the deadline at entry. The [regression](../../crates/audio-handoff/tests/pipelined_deadline.rs) forces completion after dry capture. The block is late, both output frames are positive zero and both dry samples are intact. |
| A six-input device recorded one input. A read returned 5,120 frames. | The [consumer](../../crates/audio-handoff/src/capture.rs) limits each read to the smaller of the requested count and 4,096 frames. A zero limit leaves samples queued. |
| A renewal succeeded after the callback had already decided to end the take. A stop could disagree with the end reason. | One atomic word arbitrates expiry, renewal, stop and device closure. [Forced schedules](../../crates/audio-handoff/src/capture/walk.rs) cover both winners and two competing renewals. A take armed at frame 100 with a four-frame lease admits [100, 104) and closes at 104. |
| Proof for a worker numbered 1 from an earlier preparation could release a living worker numbered 1. | [Control](../../crates/audio-handoff/src/control.rs) retains the preparation identity through `Enlistment`. Attachment and reclamation reject foreign registrations. The callback uses the original 24-bit generation field. |
| Two regions with different word and sample boundaries both used 1,424 bytes. | For one input and one output, two slots of 65 frames and three slots of 38 frames have equal byte lengths. The [mapping](../../crates/audio-handoff-process/src/mapping.rs) verifies the fixed six-word header before accessing the variable part in either direction. |
| The long run counted planned replacements and shutdown toward its quota. The timing report could count a block from the old worker. | The [long run](../../crates/audio-handoff-process/examples/long_run.rs) counts faults among attached workers. The [fault run](../../crates/audio-handoff-process/examples/fault_run.rs) requires the immediate successor to play after each scheduled failure. |

The control side opens a local worker through `Control::open_worker`. A registration allows one start across all clones and both placements. [Startup tests](../../crates/audio-handoff-process/tests/starts.rs) check a failed initial launch, a duplicate launch while the first worker is alive and an unused registration retired before launch. A process keeps its registration at the parent and receives the numeric generation. `Gone::returned` returns no proof for a worker opened by number alone. A trusted adapter must start the correct program against the matching region and pair a thread with its own registration. These rules add no allocation or synchronization to the device callback.

The walks use the same bounds as above. The delayed walk now distinguishes a result available at entry from one completed during capture. The dry walks test competing end claims. The counts are for the revised set of states.

| Walk | Short | Every atomic step |
|---|---:|---:|
| Takes | 165,585 | 864,366 |
| Lease | 413,044 | 2,511,293 |
| Same period | 2,241,532 | 12,253,839 |
| One period later | 573,100 | 4,243,343 |

Run the four full walks with the [command above](#every-order-of-steps). The two timing-accounting tests live in the example and need this additional invocation.

```sh
cargo test --release --locked --offline -p librecompose-audio-handoff-process --example fault_run
```

The timing interval starts when the parent first observes the old worker's line close. It ends at the return of the first callback that reports playback from a later generation. If playback already resumed before closure was observed, the report records the ordering without estimating an interval. A held-slot check compares the slot words at observed closure and immediately before reaping. The [forced ordering test](../../crates/audio-handoff-process/tests/worker_ends.rs) separately verifies that neither occupied slot can be offered again until the corresponding process is reaped and the registration reclaimed.

**Linux recheck on 23 December 2026.** The corrected audio crates contribute 154 tests to the workspace. The four full walks and two example tests run separately. The [compiled panic check](#the-compiled-code) also passed with its test clock. The following observations came from the [fault and long run commands](#the-fault-run-and-the-long-run) with local process communication available. A restricted shell denied the worker's local socket query. The same tests ran in the IDE terminal without changing the protocol.

| Frames per period | Played | Captured / presented frames | Immediate successors heard |
|---:|---:|---:|---:|
| 64 | 8,055 / 8,250 | 528,000 / 528,000 | 3 / 3 |
| 128 | 4,031 / 4,125 | 528,000 / 528,000 | 3 / 3 |
| 256 | 2,016 / 2,063 | 528,128 / 528,128 | 3 / 3 |
| 1,024 | 504 / 516 | 528,384 / 528,384 | 3 / 3 |

The long run with seed 1 covered 332,816 periods. All eight takes were gap-free. The supervisor counted 9,146 requested kills, 217 hang responses and 1,037 independent exits. Each of these 10,400 faults was followed by playback from a newer generation. One later block can establish recovery after several successive failures. In 65 cases playback resumed before the supervisor observed the line close. The run compared 4,506 held slots before reaping, excluding shutdown. These are counts from one execution under ordinary scheduling.

After reaching its quota the supervisor stops requesting kills and proactive replacements. It waits for playback from a newer generation within the device's period limit. A further exit or hang resets that check. The final comparison requires a later generation to have played after every recorded fault. Neither successful playback nor any duration measured here qualifies real devices or plug-ins.

## Boundaries

- **The mapped file can be shrunk.** Whoever holds the file can do it, and the other side dies at its next access. The worker closes the file once it has mapped it, but a hostile one could keep it. The product needs a memory object that a worker cannot shrink.
- **The file belongs in memory.** On a disk the first write to a page enters the kernel, again after each time that the kernel has written the page back, and it may wait there. `/tmp` is a `tmpfs` on the machine of these figures. On macOS the directory for temporary files is on the disk.
- **A thread that hangs keeps its slot for good.** With two slots, the second hung thread ends the effect until the next preparation. A crash on a thread takes the take with it. Only a process can be killed.
- **A region serves one preparation.** `prepare` refuses memory that was used before, because a worker of the time before could still write into it.
- **An orphan ends by `abort`.** A thread of the worker waits for the end of its starter and then aborts the process, because an orderly exit could wait for an effect that hangs. That can leave a core dump, and an effect that catches the signal could delay it. A process that the effect itself has started is not covered.
- **The line to a worker process has one direction.** The worker says that it is ready and whatever else it likes. The starter only listens, and the end of the line tells the worker that its starter is gone. What A2b and A3 want to tell a running worker needs a way of its own.
- **The hang rule reports, it does not judge.** A worker that never gets to an offer in time looks like a hung one. A worker that always answers late never hangs. Both show in the counters. What to do about them is A2b's.
- **A hostile worker can keep its successor out** for as long as it lives and goes on writing over the header, and it can garble what its successor plays. The supervisor kills it first.
- **The proof needs word of the end.** A program that was started with the signal `SIGCHLD` ignored never hears how its children end. Then `reap` returns an error, there is no proof, and the slot stays taken. The supervisor of A2b has to set the signal back first.
- **Something else that starts a process** at the same moment as a worker can keep the worker's line open. `WorkerProcess::start` lets only one thread at a time start a worker, but it knows nothing of others. On Linux that lasts for a moment. On macOS it can last as long as that process lives, because there the standard library first makes a socket and then keeps it from other programs. This was read in its source and did not run.
- **A consumer has to release its take.** If it is dropped before that, no other take can be armed until the next preparation.
- **Both sides poll.** The worker keeps a core busy, and so does the callback while it waits.
- **One device epoch.** A new rate, a new number of channels or a counter that starts again needs a new preparation with a new region.
- **One period later wants periods of one length.** A block plays only into a period of its own length. A device that changes the length all the time plays silence each time it does.
- **Windows is not assigned.** The process crate refuses to compile there. The safe crate has no platform code.

## What did not run

| Not run | What stands in its place |
|---|---|
| macOS on Apple Silicon | Nothing. The code uses the strongest ordering for every word that hands something over. |
| A real device, a real plug-in, a loopback | Nothing. G1 does this. |
| ThreadSanitizer and AddressSanitizer, which the [development plan](../development.md#setup-and-evidence) lists for A2 | The pinned stable toolchain offers neither. The first crate has no `unsafe` code. The second has six short `unsafe` blocks and two `unsafe impl`s, each with its reason beside it. The walks cover the orders of steps. An [experiment](#sanitizers-as-an-experiment) with the flag that unlocks unstable options stands beside this and does not replace it. |
| Weak memory | The argument [above](#why-a-sample-that-one-side-reads-was-written-completely) |

### Sanitizers as an experiment

The tests of both crates ran once with each sanitizer, through the variable that unlocks unstable options of the pinned toolchain:

```sh
export RUSTC_BOOTSTRAP=1 TSAN_OPTIONS=exitcode=0
for sanitizer in address thread; do
    RUSTFLAGS="-Zsanitizer=$sanitizer -Cunsafe-allow-abi-mismatch=sanitizer" \
        cargo test --release --locked --offline --target x86_64-unknown-linux-gnu --target-dir target/$sanitizer \
        -p librecompose-audio-handoff -p librecompose-audio-handoff-process --lib --tests
done
```

AddressSanitizer had nothing to report about the 137 tests. ThreadSanitizer reported 89 data races, and between 86 and 110 in other runs. All of them are in the standard library: in its channels, in what a finished thread hands over or frees, and in what an `Arc` frees. The standard library is not built for the sanitizer, which therefore cannot see how it synchronizes. None was about a word or a sample of a region. ThreadSanitizer does not know that a weaker ordering could fail on another processor.

### The Mac checks that remain

In this order:

1. The four verification commands on Apple Silicon: `./scripts/doctor.sh`, `./scripts/check.sh`, `cargo test --workspace --locked --offline --release` and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items`.
2. The long run with several seeds. It gives the ordering of Apple Silicon a chance to show.
3. The fault run and the measurements, with the file system that held the file.
4. No process left behind after `kill -9` of a long run, and what macOS does with the aborted workers.

## Choices for the owner

None of these is decided here. Each proposal says what speaks for it, so that a no is as easy as a yes.

### D-01 · Where the effect runs, and what the product promises

| | On a thread of the recorder | In a process of its own |
|---|---|---|
| The effect stalls | The take is whole, the monitor is silent and plays again by itself | The same |
| It hangs | The take is whole. The thread cannot be ended, so its slot, its memory and maybe a core are gone until the recorder starts anew. With two slots, the second hung thread ends the effect. | The take is whole. The process is killed, and the monitor is silent for the hang limit and until a new one plays. |
| It crashes | The take ends there, with everything else in the recorder | The take is whole. The monitor is silent until a new one plays. |
| It writes where it must not | Nothing can be promised | It can garble the sound that plays, also that of its successor while it lives. The take is whole. With the mapped file of this package a hostile worker could still end the recorder, see the [boundaries](#boundaries). |
| Median round trip, 64 frames | 1.40 µs | 1.38 µs |
| A core | One is busy for each worker, as long as both sides poll | The same |
| What else it costs | Nothing | A supervisor, the memory of a process for each worker, the start of a process for each replacement, and settings that must be saved before the crash. The window of a plug-in belongs to another process than the desktop. None of this was measured. |

The request at the top of this page can only be kept with a process. While both sides poll, the [exchange](#measurements) costs about as much there as through a thread. **Proposal:** promise a whole take only for effects outside of the recorder's process, and never load a plug-in of somebody else into the recorder. What shares a process fails together. One worker at a time was tried here, so whether each track gets a process of its own is a question for A2b and A4.

### The fallback

| Fallback | For | Against |
|---|---|---|
| Silence, as now | Nobody mistakes it for the sound. It cannot be louder than what was playing. | The player hears nothing of what they play |
| The dry input | The player can go on | An amp plug-in changes the level and the sound a lot. A sudden switch can startle, and it can feed back. |
| The last block again | It hides a single miss | It is a wrong sound at the right time, and a longer gap turns into a buzz |

**Proposal:** silence, and a dry monitor only as a setting that the musician turns on for an input. A hard cut clicks, so A4 should add a short fade when real sound is there.

### The lease

The lease is how long a take goes on when the control side is gone. A longer one forgives a longer pause of the control side. A shorter one ends an unattended recording sooner. **Proposal:** two seconds, 96,000 frames at 48 kHz, renewed every 200 ms from a thread of its own, so that several renewals in a row may be late. It should become longer once a desktop that crashed can come back and take over a running take. Then it has to cover the restart. No measurement stands behind this.

### The hang limit

The limit is how long the monitor stays silent before the supervisor kills a worker that does not answer. Killing too early turns a short stall into the start of a new process and loses what the plug-in had not saved. Killing too late prolongs the silence. The [fault run](#the-fault-run-and-the-long-run) measures a synthetic monitor interruption. It provides no upper bound for plug-in startup, state restoration or scheduler delay. **Proposal.** Start A2b with one second, 48,000 frames at 48 kHz, and compare it with measured stalls and recovery times before choosing a product threshold. The experiment above uses 9,600 frames.

### What G1 has to measure to choose the mode

One period later costs a whole period of delay, 1.3 ms for 64 frames and 5.3 ms for 256. In return the effect gets the whole period instead of the budget, and the device thread never waits. To choose, G1 needs, for each interface and each length of a period:

1. how late the callback starts and how long it takes, with a real interface and real plug-ins,
2. the round trip with the wake-up that the platform offers, instead of polling,
3. the missed periods in an hour at budgets of 50, 70 and 85 % and one period later, at the load that the product wants to allow,
4. the delay from the string to the ear in both modes, by loopback,
5. whether the system tolerates a device thread that waits for most of its period,
6. how often the device changes the length of its periods, because one period later each change costs one period of silence.

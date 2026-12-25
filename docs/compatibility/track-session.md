# Track editing in the desktop session

The existing Open call accepts `guitarDuo`, an original 20-bar exercise in 4/4 at 120 quarter notes per minute. Both guitars play the open first string at the first beat. The second guitar also plays it on beat two. Bars 2 and 3 are empty. Each guitar has one staff and one voice.

Read may name the desired staff through `page.staff`. The response identifies the active staff and returns every part of the projected score window. Note and duration changes target the submitted note, event or voice slot. In the example, setting guitar 2's first note to fret 2 changes its written pitch from E5 to F♯5. Guitar 1's note and guitar 2's second note stay on E5. The committed preview at 48 kHz contains MIDI 64 and 66 at frame 0, and MIDI 64 at frame 24,000.

## Whole bars

Two through eight parts can use the existing whole-bar commands when every part is a standard six-string guitar with no capo, octave-down written transposition, one staff and voice 1. The built-in 22-fret instruments and 24-fret guitars both qualify. Single pitched and fretted parts remain eligible under the [whole-bar rules](measure-session.md#supported-profile-and-limits).

Copy and Cut capture all parts with each event's original voice slot, exact onset, written duration and note content. A chord or a written rest pastes back to its own staff. Music or a written rest in any destination part requires confirmation at the current revision. Cut and Clear remove events across the selected bars. Insert, Duplicate and Delete update the shared measure grid once. Deletion restores inherited clef, key and dynamics on each surviving staff where needed. Paste and Clear retain the destination staff markings.

The same editable bar profile and aggregate command and identity limits apply to the whole gesture. Every musical bar action submits one validated edit. Refusals leave the score, history and clipboard intact. Following a completed bar command keeps the requested staff. Undo and Redo follow the affected region through the existing history rules. Save writes every part to one project and reopening starts a new session.

## Headless checks

Run from the application root using the locked development setup.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test track_session --test measures --test song
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --test track_session --test measures --test song
```

The [track session tests](../../apps/desktop/session/tests/track_session.rs) use a real session process. They cover editing and preview frames, copying a chord and written rest, confirming replacement on an inactive track, shared-grid editing, inherited context, the combined command limit, invalid multipart profiles, retry and stale commands, Undo and Redo, and Save and reopen after restarting the session process. Browser interaction, file-format import qualification, audible device output and native Apple Silicon behavior have separate checks.

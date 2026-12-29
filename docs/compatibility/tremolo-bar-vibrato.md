# Write tremolo-bar vibrato on an attack

A tremolo-bar gesture belongs to the whole attack on one staff and voice. It can span one fretted note or a chord. A [note vibrato mark](note-vibrato.md) belongs to one tone. The two widths can be different at the same position.

## Try it on a chord

1. Open **Guitar duo** on Linux and select the second guitar. In TAB, select the opening note on string 1. Move to string 2, type **1** and press **Enter** to add the second tone.
2. Select the new tone and choose **Slight vibrato** in **Playing techniques**.
3. Choose **Wide tremolo-bar vibrato**. Check the marks above the music and select each tone in the staff and TAB. The Track inspector shows the shared gesture on either tone. Only the tone on string 2 has its own Slight vibrato.
4. Save the project. Choose **Slight tremolo-bar vibrato** and save again. Compare the two Saves. One event changed and no individual note changed.
5. Choose the active tremolo-bar button again to clear the shared mark. The second tone keeps its note vibrato. Undo and Redo the clear. Reopen a saved version to check the stored widths.

[Desktop MIDI preview](vibrato-preview.md) moves the pitch of every sounding member of the chord at four cycles per second. An independent note gesture adds its own motion. A Dead stroke remains unpitched. Editing the score stops a running preview. No hardware capability is inferred from a written gesture.

## Editing rules

Select an individual fretted tone to target its attack. An open string qualifies. A chord may include Dead notes if at least one tone sounds. Before turning the last sounding tone into a Dead note or removing it while only Dead siblings would remain, clear the shared gesture. Deleting the sole remaining tone removes its event and the gesture together.

No member of the marked attack can be tied, including a member whose tie branches. Remove existing ties and [bends](bend.md) before adding the shared gesture. Clear the gesture before tying a tone. A rest, empty time, grace note, pitched-only part, percussion part or range selection cannot receive this edit.

Changing the duration, editing a stop or retuning a supported guitar keeps a valid gesture. Each written repeat uses the same authored attack. A copy receives a fresh event identity and preserves the captured width independently of later edits to the source. Beat and measure pastes preserve the gesture once per attack and retain the established overlap, tie and replacement checks.

## Session and file compatibility

The local editor sends a single `setTremoloBarVibrato` edit with the current page’s `event` name and a required `vibrato` string of `slight`, `wide` or `off`. The updated notes cell carries `tremoloBarVibrato` only while marked. Individual tones keep their own optional `vibrato`. The local action grants no new automation rights.

A queued gesture expires if its tab loses ownership. After submission, wait for the outcome before switching tabs. A retry uses the same operation ID and target. On a lost reply, Escape ends the decision and checks the current score. An already committed edit can still be present. Clearing an absent mark on an ordinary fretted chord leaves history unchanged. A failure rejects the whole edit batch.

A marked snapshot stores the optional field `tremolo_bar_vibrato` on the event. The existing five-element `place_event` record gains a sixth string only for a marked event. Both accept `slight` or `wide`. The `set_tremolo_bar_vibrato` operation uses the event ID and a width or `off`. The public Rust constructors for `Command::PlaceEvent` and `Edit::PlaceEvent` now require `tremolo_bar_vibrato: None` for an unmarked placement.

Legacy unmarked records retain their encoding. No database migration is needed. Older applications can reject a marked Save or an operation containing the new gesture. Even after clearing it, an earlier Save can contain the mark. Keep a compatible application for that history.

A [qualifying GP7 or GPX import](gp-vibrato.md) retains one shared gesture per marked attack. Clear any [slide, Hammer-on or Pull-off](fretted-transitions.md) on the attack before adding a shared gesture.

## Linux checks

Run from the application root with the desktop dependencies installed.

```sh
cargo test -p librecompose-project-core --locked --offline tremolo_bar
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline tremolo_bar
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test tremolo_bar
npm test -- apps/desktop/test/tremolo-bar.test.ts
npm run test:chrome -- apps/desktop/test/tremolo-bar.chrome.ts
```

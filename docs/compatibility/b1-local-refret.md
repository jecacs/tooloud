# Review a fret change in a scratch tab

The [desktop session library](../../apps/desktop/session/src/proposal.rs) can try two frets on one note while manual editing continues in the same score. A deterministic Rust caller offers the alternatives. Only the trusted Rust `Host` can review and approve one. The exercise runs in process, with no user interface, model connection or audio.

## Try it

Run the [session examples](../../apps/desktop/session/tests/local_proposals.rs) from the repository root with the pinned Rust toolchain and the desktop dependencies available offline.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test local_proposals
```

1. Open **Guitar duo** as a new scratch tab. The first note on Guitar 1 is an open E on string 1. Its written pitch is E5 and it sounds at MIDI 64. Use the tab name, the working revision and the note name from the ordinary editor page.
2. Offer A at fret 2 and B at fret 3. The current score still shows fret 0. Neither choice adds an Undo step. The review shows A as F♯5 at MIDI 66 and B as G5 at MIDI 67.
3. Edit the first note of Guitar 2 manually to fret 5. Approve A with the current working revision. The first note of Guitar 1 retains its identity and rhythm. Its written pitch and TAB stop now agree with a manual refret. Guitar 2 stays at MIDI 69.
4. Undo once. Guitar 1 returns to the open string and Guitar 2 keeps the manual change. Repeating the accepted approval returns the original transaction and leaves Redo available. B stays stale because the first note changed, even though its old pitch is back.

## What the two sides can do

| Owner | Allowed operations |
| --- | --- |
| Trusted Rust `Host` | Grant read access or read plus proposal access. Review the actual before and after values. Reject, revoke, or explicitly approve a particular review. |
| Scoped caller | Read the authorized string, fret, written pitch and MIDI note from the grant's frozen basis. Propose a different fret on that string, check the choice or withdraw it. |
| Tab's command service | Stage each alternative in a separate [work version](../../crates/project-core/src/service/work.rs). Recheck the live review, grant and recorded dependencies when [committing the selected change](../../crates/project-core/src/service.rs). Own the single Undo and Redo history. |

An ordinary fretted note qualifies if its measure plays exactly once, it has no playability finding, and it is outside all ties and written fretted transitions. The caller cannot address another chord member, browse a full measure, or obtain other notes, labels or files. Switching tabs keeps the original attachment. Matching names on another window confer no access.

The trusted score review includes the stopped MIDI key and the score-derived attack key. For a natural harmonic at fret 7 on the first string, the stop is MIDI 71 and the attack is MIDI 83. The review also identifies the articulation and harmonic touch fret. The scoped caller continues to read the stopped values from its frozen basis.

A new proposal needs the original basis to remain current. An existing choice may survive unrelated edits. Its open status says it has yet to be withdrawn or consumed. Approval still checks freshness. A replacement review supersedes the earlier one. Withdrawal before acceptance wins. A late cancellation leaves accepted music and history alone.

## Retry and Save

Check the attachment before looking up an earlier success. A repeated proposal returns its original handle and cannot reopen discarded work. The same operation with changed input conflicts. After approval, use the ordinary page read for current music. A historical receipt describes the earlier transaction even after Undo. A new approval operation cannot consume the choice again.

The tab reserves each accepted approval operation across the first Save. A rejected Close leaves the tab live. A successful Close drops its local state. First Save retires the attachment just before [project adoption](../../apps/desktop/session/src/project.rs). A missing library configuration stops Save before that point. If adoption then fails, the scratch tab remains editable and needs a fresh grant. After a successful first Save, manual Undo and Redo remain available in the same tab. Scratch access ends at the handoff even if the subsequent write fails.

If the [writer](../../crates/project-io/src/writer.rs) reports an uncertain commit, it stops accepting edits and releases its live history. The last confirmed score remains visible. Reopen the project and check for [recovery](../adr/0005-project-history.md#reopening-and-comparison). Recovered work starts with empty history and requires an explicit Save to create a saved version. The local proposal receipt is never durable. Losing the attachment leaves the result unknown through this interface.

One tab can issue eight grants, open sixteen work versions and issue 32 reviews, including replacements. At most two choices can be open at once. Opened work counts even if staging fails. These exercise limits bound retained snapshots and identities in the session. They leave manual editing available.

[Full B1](../plan/project-and-mcp.md#b1) still needs trusted desktop review controls, authenticated attachment, transport and reconnect checks, and durable approval for managed projects. The local Rust handles have no stdio, webview or MCP representation.

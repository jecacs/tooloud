# Song session and local project library

Open an original MusicXML or MXL score, accept its review, edit a string or fret
and press **Play** to hear the committed score through MIDI preview. **Save**
adds the score to the local project library. Close the project, reopen it from
the library and play the same notes.

Each open document owns a Rust command service. A scratch score and accepted
import become recoverable on the first successful transfer into a project
writer. This transfer happens during the first explicit Save and preserves the
existing editor state and Undo/Redo history. The Save itself creates a durable
version. A Save error after transfer can therefore leave a managed project with
recoverable unsaved work. Opening or recovering a project in a new session
generates new page names and starts with empty Undo/Redo history. Persisted
musical IDs, notation spelling and fingerings survive the round trip. Each
native host uses its own UUID namespace for page names, import tokens and
recovery offers. A new host rejects calls addressed to a session from an
earlier process. Library projects store Too Loud scores. Import reports,
source associations and foreign file bytes belong to the live import session.

The [desktop window](../../apps/desktop/README.md#work-with-several-scores)
keeps edited scores open while adding another tab. Close asks about changes
in both scratch scores and managed projects. During Close all, decide for
each edited document before any discards. A confirmed close releases the
corresponding writer. The native window exits only after the final confirmed
quit and import worker shutdown. A caller that omits the document operation
on initial Open keeps the original single-session replacement checks.
The host serves score commands on blocking workers under one mutex. The page
cannot supply a filesystem path. If storage loses access to an active project,
for example after its directory is moved, the last confirmed score stays
readable and editing pauses. **Leave for recovery** releases its writer so the
next Open can check the disk after the directory is available again. Closing
the native window also releases the writer and preserves the stored work.

Opening a project with unsaved work offers Recover, Discard or Cancel. Discard
must name the current recovery offer and commits before the saved score is
reopened. If reopening fails after a confirmed discard, the desktop reports
both outcomes. A concurrent reader attempting to take the writer is refused
while the original owner or a pending recovery offer holds the lease.

The native library is the application's local data directory under `projects`.
The development preview uses an opt-in existing private absolute directory such
as one created by `mktemp -d`. Start the preview server with
`TOO_LOUD_PREVIEW_LIBRARY` set to that directory. Import and MIDI preview also
work without a project library. Browser refresh creates another client. That
client may see Busy until the original project is closed, the old client is
evicted, or the preview server is fully restarted. Stop the old process before
testing fresh-process recovery.

The library allows up to 1,024 entries. Its numeric slots stay stable across
saves. If creation fails after allocating a slot, its files remain available
for inspection. Save can refuse score features the current storage format
cannot represent, including percussion kits. The local project snapshot limit
is 8 MiB. A larger imported score remains editable as scratch. Saving a current
score that fits preserves both history stacks, including entries whose target
exceeds the limit. Undo or Redo refuses such a target and leaves the current
score, stored versions and both stacks intact. You can keep editing and save the
current score.

MIDI preview has its own support limits. See [the storage contract](song-storage.md) and
[the preview contract](song-preview.md). Native behavior on macOS and audio
output on real devices require separate qualification.

The Linux [Song check](../../apps/desktop/src-tauri/linux/song-check.mjs) uses
the isolated software compositor and sends the test editor a native X11 close
request. It checks Cancel, Discard and reopening the saved project in a fresh
process while keeping WebDriver available through the close decisions.

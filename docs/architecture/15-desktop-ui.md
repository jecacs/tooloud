# Desktop and score interaction

[Architecture](README.md) · [Editor plan](../plan/editor.md) · [Renderer decision](../development.md#decisions-and-failure-responses)

## Open scores in one window

[DocumentDesk](../../apps/desktop/src/workspace/DocumentDesk.ts) routes the shared port by session identity. A title can change or match another score. Each open score owns an editor and its view position. Only the active one mounts a sheet. Switching stops its preview and retires pending selection reads. A checked result stays with its issuer even when two documents have the same revision.

The [session host](../../apps/desktop/session/src/documents.rs) separates tabbed Open from the legacy replacement protocol. The [project coordinator](../../apps/desktop/session/src/project.rs) keeps one writer per open project and returns the owning session on a second Open. A recovery decision reserves its offer before a different writer can open. Closing a tab requires its own confirmed result. A repeated close request can recover that result after the tab is gone. It cannot authorize closing another document.

[Window checks](../../apps/desktop/test/document-tabs.chrome.ts) follow duplicate titles, history and keyboard input. [Lifecycle checks](../../apps/desktop/test/document-safety.chrome.ts) exercise delayed replies, Save refusal and writer release. [Host tests](../../apps/desktop/session/tests/documents.rs) cover session identity and operation replay.

The [saved version panel](../compatibility/saved-version-review.md) uses the same named project connection. The live tab activation, working revision and current saved head jointly determine whether a result can be shown. Closing the panel retires its presentation. The shared read slot stays occupied while an earlier request is still in flight.

## Editing written events

The [editor](../../apps/desktop/src/editor/editor.ts) keeps one explicit selection, either bars or written beats. A beat range belongs to one session, revision, part, staff and voice. Its two endpoints identify bars, exact onsets and events. Release a moved pointer before editing its new range. The mounted sheet checks the current visible drawing, exact target and session before admission, queued submission and replacement confirmation. A pending range read never authorizes a fallback to the current bar. Whole-bar commands keep their [existing clipboard and identity rules](../compatibility/measure-session.md#clipboard-and-identity).

The [session host](../../apps/desktop/session/src/passage_host.rs) holds one detached passage for the window. An operation ID and source session distinguish transfers even at equal revisions. Copy and Cut compare the previous token. Paste names the token it depends on. A repeated accepted operation returns its receipt without republishing old contents. Save and closing the source tab leave copied values available to another tab. The system clipboard is untouched. These commands depend on the active window's transient selection, clipboard and interactive approvals, which grant no authority to MCP or AI.

The [planner](../../apps/desktop/session/src/passage.rs) resolves issued names against the current score. Copy retains written values, rests, chord membership and internal ties. Paste lays out exact values within each bar. An explicit range must start and end at the same positions as that layout. The destination allocates fresh identities. A tie leaving a replaced interval, an event crossing a bar boundary, a partial overlap with a destination event or an incompatible setup stops the transaction. An occupied destination requires a separate replacement decision in the editor. A fresh drawing can confirm the same target after rechecking its session, revision, selection and visibility. A changed target or clipboard needs a new decision.

Clear replaces sounding events with equal-duration rests. Marking a group preserves the tone identities. A range spans up to 16 written bars. Clear charges two commands per sounding event and a technique charges one per changed tone. Copy and Cut charge the future placements and their internal ties. Cut also checks the Clear budget independently. Paste charges placements, internal ties and deletion of occupied events. Each edit stays within 256 commands and 1,024 new identities.

Each mutation uses one existing core edit and the same project writer as a note change. Undo and Redo remain local to the edited document. The [host checks](../../apps/desktop/session/tests/passages.rs) exercise named submit records, transfer and replay. The owning editor reports a pending delivery and offers an exact retry when it can accept Enter. Its footer stays current when Close or a tab change is blocked. Menu recovery may return focus to the originating sheet while the interaction still owns focus. While all four attempts are pending, the footer reports that no further request was issued. An indefinitely silent transport can hold the action fence until a checked result or loss of the score session.

## Repeating a passage in the local editor

The [scope indicator](../compatibility/bar-action-scope.md) identifies the target of an edit. The preview captures its own [loop target](../compatibility/loop-range.md) once at Play. The active sheet and TAB use the same presentation time. Playing a passage preserves the document, editing caret, selection and history. [Follow playback](../compatibility/playback-follow.md) uses a read-only page when the music moves beyond the editing page. Its first click returns to editing. Only current editable ink can identify an edit target.

```mermaid
flowchart LR
    Selection["Written bar selection or caret"] --> Range["Frozen performed range"]
    Speed["Speed for this open score"] --> Range
    Plan["Rust plan and occurrence anchors"] --> Range
    Range --> Timing["Checked frame projection and loop period"]
    Clock["Preview sample clock"] --> Frame["Current frame within the range"]
    Timing --> Frame
    Timing --> Queue["Bounded Web Audio queue"]
    Frame --> Line["Linked staff and TAB playhead"]
    Frame --> Demand["Playing bar, revision and active staff"]
    Demand --> Layout["Editing drawing or read-only playback drawing"]
    Layout --> Line
```

The editor captures [speed and loop scope](../compatibility/practice-speed.md) at Play. Rust checks the complete score and the repeating interval. The browser evaluates queued sound and visible position independently on the same captured period. The [Rust map](../compatibility/preview-position.md) separates performed frames from coordinates used for interpolation. [The overlay](../compatibility/score-playhead.md) uses the currently installed geometry. A missing map leaves the bar indicator available. Playback does not require the sheet to initiate a new layout on each tick.

## Workspace and background work

The [desktop UI plan](../plan/ui.md) describes the next window changes and their checks. The [existing workspace](../compatibility/score-workspace.md) uses one editor per open score. Each score shares one history across its tracks, voices and linked views, with [per-part preview controls](../compatibility/score-workspace.md#track-preview-mix) and a shared master level. The combined studio diagram below describes the longer-term design.

**Proposed** · [S2](../compatibility/s2-desktop-editor.md) opens the first window, a Tauri shell with a TypeScript editor for the score. S5 joins the editor, arrangement, studio controls and proposal review.

```mermaid
flowchart TB
    Shell["Desktop shell"] --> Score["Score and TAB"]
    Shell --> Arrange["Arrangement"]
    Shell --> Studio["Mixer and transport"]
    Shell --> Review["Work versions and A/B"]
    Shell --> Tasks["Agent task, scopes and local cancel"]
    Tasks -->|Requests| Service
    Score -->|Edit| Service["Rust project service"]
    Arrange -->|Place clip| Service
    Review -->|Approve| Service
    Studio -->|Mix edit| Service
    Studio -->|Transport| Service
    Service -->|Session control| Supervisor["Native supervisor"]
    Service -->|Plan| Supervisor
    Supervisor -->|Open editor| Editor["Native plugin window"]
```

All writable project changes, including persisted mix parameters, pass through Rust. The native side provides meters, device position and plugin state. Viewports request visible waveform tiles. The UI never schedules individual notes. Playback, capture and editing remain available without an MCP client.

S5 begins with a proposal diff. [AI4](../plan/ai-studio.md#ai4) adds versions, evidence source, stop reason, remaining budget, local cancellation and selective review. Selecting only drums from a band creates a new diff and audition. [AI6](../plan/ai-studio.md#ai6) displays the active inputs, track, take and deadline beside an independent local Stop. Closing chat leaves the workstation controls available.

[Whole-score activity](../compatibility/score-workspace.md#whole-score-activity) uses a bounded read for the visible overview. The detailed map and both linked views keep using the normal editing page. Inspecting an overview cell changes only the map. A confirmed jump to an off-page cell enters the navigation queue with its part, measure identity and written number.

## One gesture at a time

**Implemented** for [S2](../compatibility/s2-desktop-editor.md) · A key or a click becomes one gesture. The next one starts when Rust has answered the one before it, on the page that came with the answer. Later keystrokes that rely on a failed move or an obsolete click must not edit a different position. An explicit valid click can establish a new target.

```mermaid
sequenceDiagram
    actor M as Musician
    participant E as Editor
    participant R as Rust session
    participant S as Stage
    M->>E: 0 and Alt+Down at once
    E->>R: Insert string 1 fret 0 at revision 0, operation A
    Note over E: Alt+Down waits
    R-->>E: Receipt with event e1 and note n1, page of revision 1
    E->>S: Draw revision 1
    E->>R: Move n1 to string 2 at revision 1, operation B
    R--xE: The answer is lost
    E->>R: The same request again, operation B
    R-->>E: The first receipt, page of revision 2, lastOperation B
    E->>S: Draw revision 2
    S-->>M: Both views show n1
```

Rust owns the editable score, lists the places where the caret can stand and identifies the pitches and playable strings. The [editor](../../apps/desktop/src/editor/editor.ts) checks the projected stop grid, gaps, fretted pitches, tuning and techniques. The [bar context validator](../../apps/desktop/src/editor/bar-context.ts) checks effective clefs and key signatures, staff positions and bar boundaries. A change to a Rust projection rule needs the matching validator and workflow checks. Fret digits wait until they are complete, then become one command. An unresolved reply retains its operation identity for the [editor’s recovery workflow](../../apps/desktop/README.md#work-with-several-scores).

The receipt identifies the original result. The page identifies the current state. Its `lastOperation` names the request that advanced the revision, or is null at open. Refusals, unchanged edits and retries leave it alone. When an answer was lost, a newer revision alone cannot prove that the queued Undo belongs to that edit. Replaying a historical Undo or Redo after later work cannot pull the viewport back to the old region.

## Which note did the musician click?

The [editing sheet](../../apps/desktop/src/editor/Score.tsx) supplies the acknowledged staff and voice number to the [notation adapter](../../packages/notation-adapter/src/voice-ink.ts). Switching between existing voices can reuse the same score and revision, so the editable drawing also depends on those two values. When the read succeeds, the sheet hides a differently focused drawing until the matching one is installed. The passive playback page keeps its own presentation.

Voice emphasis changes paint only. The [drawing checks](../../packages/notation-adapter/test/voice-focus.test.ts) compare focused and neutral geometry, including shared rest bodies and dots, accidentals and ties. Selection still resolves the projected note on the active staff and voice.

**Implemented** for [S2](../compatibility/s2-desktop-editor.md) · A hit test is meaningful only for the document revision and layout generation that produced the visible geometry.

```mermaid
sequenceDiagram
    actor M as Musician
    participant UI as Editor
    participant L as Layout
    participant R as Rust core
    UI->>L: Project revision 8, layout 1
    M->>UI: Resize
    UI->>L: Project revision 8, layout 2
    L-->>UI: Drawing and bounds of layout 1
    UI->>UI: Discard both
    L-->>UI: Drawing and bounds of layout 2
    UI->>UI: Show both in one step
    M->>UI: Click TAB and change fret
    UI->>R: Edit note g1 at revision 8
    alt Revision and constraints valid
        R-->>UI: Revision 9 and affected region
        UI->>L: Refresh both views
    else Conflict
        R-->>UI: Reject and explain
        UI->>UI: Refresh before retry
    end
```

In a blank bar there is no note to hit. Rust lists the places of the insertion grid, and the [adapter](../../packages/notation-adapter/src/hit.ts) tells which one lies under the pointer. Empty time is drawn from cells without an identity, so padding never reaches the document. The [stage](../../packages/notation-adapter/src/stage.ts) replaces drawing and bounds together and refuses every layout of an older request, an older revision or a closed session. A new width or zoom creates another layout even at the same revision. Until it arrives, stale marks are inert. Pending digits and fingering choices cannot be placed on stale geometry. The staff caret follows the selected head of a unison. A height between two lines of the page belongs to the staff whose notes reach there, and otherwise to the nearer one. A bar that is too dense for the window becomes wider and scrolls inside of the score. A window of 16 bars is laid out afresh after each edit, near bar 1 as well as near bar 256.

## Import without changing the open document

**Local S3 candidate** · The file input sends bounded chunks to the Rust host. The host keeps the current score open while a disposable worker parses the selected bytes.

```mermaid
flowchart TB
    File["Selected score"] --> Upload["Selection bound to session, revision and generation"]
    Upload --> Worker["Bounded import worker"]
    Worker -->|Guitar Pro| GP["GP adapter"]
    Worker -->|MusicXML or MXL| XML["XML adapter"]
    GP --> Result["Candidate, source evidence and loss report"]
    XML --> Result
    Result --> Check{"Rust validation"}
    Check -->|Valid| Review["Show diagnostics"]
    Review -->|Explicit acceptance of editable candidate| Open["Open a new session with empty history"]
    Review -->|Decline| Keep["Keep current document"]
    Check -->|Invalid| Keep
    Worker -->|Cancel or failure| Keep
```

Review shows the source format, diagnostic counts and supported content. The bounded report retains the first reason a score can only be reviewed, as well as the first fatal error. Decline keeps the current selection and history. Cancel can send the selection generation before its upload token arrives. Newer choices advance the host's generation for the current editing session. Expiry or a newer document revision also retires the review. Before opening a new tab, the host rechecks the issued token and revision of the requesting score. A repeated acceptance returns its recorded receipt, with a current page if that session is still open. The editor discards old drawing and gesture targets when it opens the imported session.

The browser preview gives each Rust process a server-generated namespace for document identities and upload tokens. A preview process that replaces an evicted process can open a fresh score. Delayed requests retain their original scope, so a coincident revision cannot attach them to that fresh score.

The Rust reader preserves the numbered MusicXML voices in plain XML and MXL. For one supported guitar, the shared builder checks every written voice for complete bars before offering editing. The [numbered voice checks](../../apps/desktop/session/tests/import_voices.rs) cover sparse numbering, ties, explicit rests and missing bars. Guitar Pro uses pinned alphaTab with its own source proofs and voice restrictions. For [two voices on one GP7 or GP8 guitar](../compatibility/gp8-paired-voices.md), the worker checks the source occurrences and reader projection. The host checks the selection name and content digest, the worker’s format and capability claims, and the typed [paired evidence](../../apps/desktop/session/src/import/gp/pair.rs) against the reconstructed measures, events and scoped marks before preparing a project. The existing review token governs installation. A score can remain available for review when its notation exceeds the editor’s display or editing support. See [S3 import evidence](../compatibility/s3-import.md) and [trust boundaries](16-security-boundaries.md).

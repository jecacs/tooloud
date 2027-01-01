# P1a · Save a score and resume interrupted work

[Project history decision](../adr/0005-project-history.md) · [Storage plan](../plan/project-and-mcp.md#p1) · [Standalone package](../../crates/project-io/Cargo.toml)

From the repository root, with the pinned Rust toolchain, cached locked dependencies and a local SQLite development library:

```sh
export RUSTUP_AUTO_INSTALL=0 CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0
m=crates/project-io/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test history two_saves_reopen -- --exact --nocapture
cargo run --manifest-path "$m" --locked --offline --release --example saved_score
```

The example writes the original eight-bar score and two generated PCM WAV sources to its own private fixture directory. It saves V1, changes the guitar's first string from fret 0 to fret 2, saves V2 and verifies both immutable IDs in a fresh process. V1 has written E5 and sounding E4 at MIDI 64. V2 has written F♯5 and sounding F♯4 at MIDI 66. The same event and note IDs survive both saves. Reopen selects V2 in a fresh session with empty Undo and Redo. The parent removes its fixture after the child exits. To reproduce the filesystem observations below, point `TMPDIR` to a private directory on local ext4.

## Working contract

- `Writer` is the trusted local owner of a private project directory. It acquires an exclusive nonblocking lock on the stable `.project.lock` before opening SQLite, pins the canonical directory, lock and database identities, and checks regular single-link database and sidecar entries. Create requires a fresh empty directory. Open validates the provisional SQLite application and schema versions and the lineage head before enabling writer settings.
- SQLite WAL with effective `synchronous=FULL` is the publication boundary. A transaction checks the expected header and commits work, revision and identity high-waters, saved-version pointers and operation receipts together. SQLite and the directory sync must complete before a durable reply. Reopen checks the generation's head checksum, working snapshot, latest Save, latest receipt, catalog and retained record references, then performs a checked FULL-sync writer commit and directory sync before resolving receipts. A failure at either barrier fences durable actions and preserves the previous confirmed snapshot for reading. A fresh reopen can reconcile an uncertain result by the original operation identity. Requests are never run to reconstruct results.
- Project identity, persistent lineage, database generation, document revision, saved-version identity and session epoch have independent lifetimes. Sessions and transactions are qualified by the issuing epoch. The per-lineage session registry rejects reuse of a random session identity. An exact durable retry returns the original revision, transaction, effect and exposed allocated IDs. An altered envelope conflicts even across endpoints. An old operation whose receipt is absent has unknown outcome. Rejected allocating edits persist retirement without binding a receipt. A storage size refusal runs before core publication and preserves the session history and any captured Save. The complete checked request bytes can be retained by the local caller across its own restart.
- Save captures an immutable snapshot in a single outstanding ticket. Finishing Save publishes the captured version and its pointer while an intervening edit stays in the work record and remains recoverable. Fresh explicit Saves each retain a version. Save keeps both Undo and Redo. Close with Save keeps the writer open if newer content is dirty. Cancel keeps the current session. Discard requires an operation identity and durably suppresses the work at the captured revision and digest before releasing custody.
- On the first desktop Save, snapshot validation runs before the library creates a directory or reserves a slot. A refused snapshot leaves the library and the editable scratch score intact. An exact retry returns the same refusal. After a successful check, the writer initializes the slot with the checked snapshot and takes over the live editor, including Undo and Redo. A separate Save transaction creates the first saved version. Allocation or initialization failure retains the scratch editor and any artifacts. Existing entries and artifacts stay available for inspection. Opening a slot with only an incomplete initialization footprint explains that its files have been kept. If another window is still saving, try again after it finishes. Work confirmed before the first explicit Save still offers recovery.
- Opening interrupted work exposes the latest Save and a distinct recovery offer. No prior Save means the saved side is empty. The offer is bound to the lineage, generation and work digest. Acceptance opens an empty-history session and leaves the work unsaved, so a second interruption offers it again. Explicit recovery Discard records the disposition. Clean reopen after Undo preserves the revision and entity retirement high-waters without a recovery prompt.
- Inspection compares immutable versions by stable note and rhythmic event identities, written and sounding spelling, rhythm, fret and explicit overrides. A trusted same-lineage restore uses the core's existing publication and Undo/Redo path. Whole-state publication and its history steps invalidate outstanding dependency reads, including individual cells.

## Format and local assumptions

The provisional format stores canonical versioned JSON snapshot bytes together with SHA-256 digests in SQLite. A snapshot has an 8 MiB byte limit checked before loading the payload. Bounds also apply to collections, catalogs and request and receipt records. The adapter reconstructs content through exact core constructors and validates the whole aggregate. Core identities use fixed-width big-endian bytes and canonical hex on disk. A checked historical revision and entity retirement watermark are stored alongside the musical content, including exhaustion.

The original P1a scope follows. The current reader also supports [checked repeat sections](repeat-sections.md#implementation-boundary) and [written ties](tie-editing.md).

P1a supports fretted and pitched instruments, ordinary metered and pickup bars, rests, notes and chords, exact written rhythm, pitch spellings and overrides, staff settings, performance tempo changes and explicit performance form, including repeated bars. It supports source rates and extents, audio tracks, clip ranges, exact elapsed and beat anchors and links to named occurrences. The adapter refuses percussion, grace events, ties, authored repeat markers and written tempo markings. It also refuses an elapsed anchor outside the format's exact rational range. Tests cover a 4/4 guitar and piano score with multiple soundings, explicit spelling and source channel order.

A bounded catalog stores SHA-256, byte extent and ordered channel identities for each original. The restricted portable file name is a single basename in the project directory. Original files are created once at project initialization and verified on open, Save and version inspection. Missing, changed or linked originals produce diagnostics. The adapter preserves their bytes. The source's sample rate and frame extent are part of the musical snapshot. Media bytes are opaque to the adapter.

The verified custody model is cooperating processes on a private local Unix directory, with external replacements detected at checked boundaries. Simultaneous noncooperating changes between filesystem checks, directory copying that duplicates the lineage, network filesystems and hostile database modification are outside the verified model. Damaged records are refused before reconciliation, with source and version data left in place. Salvage to a separate destination and format migration are future work.

## Evidence and resume

The first cycle is [history.rs](../../crates/project-io/tests/history.rs). The fixture preserves 384,000, 504,000 and 864,000 at 48 kHz. In the 96 QPM starting-tempo variant, the 8-second take remains at frame 384,000 and the beat clip moves to 480,000. The separate repeated form plays the continuous take once and the linked loop on the specified pass.

[Storage tests](../../crates/project-io/src/writer/tests.rs) interrupt real child processes before commit and after durable publication for edit, Save and Discard. They also crash immediately after recovery acceptance, inject a failure at a commit or directory sync boundary, fail a second reopen barrier and then reconcile under a new writer. A real SQLite writer transaction blocks reconciliation until released. A held read transaction delays checkpointing. Tests include aliased writer exclusion, replaced custody files, stale generation, malformed and oversized snapshots, damaged lineage pointers, missing work, mixed-generation metadata, a missing older version, checksums, broken links and media refusal. The near-limit control holds a Save ticket through an 8 MiB boundary refusal and confirms the retired identity remains unavailable after reopen. The [core tests](../../crates/project-core/tests/snapshot_resume.rs) show ID reuse and revision loss from content-only reconstruction, then verify checked metadata and proposal invalidation.

The local standalone checks ran on Linux x86_64 (kernel `7.3.9-1-cachyos`) with Rust 1.100.1, system SQLite 3.55.0 and private disposable fixtures on ext4. Debug and release each passed 25 tests. Three helper test entries run only when spawned by their parent tests. The pinned reader retained 2,142,432 WAL bytes across 64 edits, with 20 of 520 pages checkpointed while held. Once released, truncation reduced the WAL to zero bytes and the project reopened successfully. This is a fixture observation for local process interruption and checkpoint pressure.

The implementation and verification are local to the P1a scope. The next qualification work is native Apple Silicon, product storage and physical power-loss testing, migrations, broader score features, external-media collection and integration with live recording, plugins and remote callers.

For future capture integration, [A5a](a5a-checked-writer.md) records saved and originally unsaved take origins separately. A first project Save must retain the take's existing origin and bytes. Preserve unplaced originals. The project will need a single transaction covering source attachment and the take disposition before it can return a durable attachment receipt.

Run the standalone gates as well as affected project-core and workspace gates. The package is isolated from the outer workspace.

```sh
m=crates/project-io/Cargo.toml
cargo generate-lockfile --manifest-path "$m" --offline
cargo fmt --manifest-path "$m" --all --check
cargo clippy --manifest-path "$m" --locked --offline --all-targets -- -D warnings
cargo test --manifest-path "$m" --locked --offline
cargo test --manifest-path "$m" --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --manifest-path "$m" --locked --offline --no-deps --document-private-items
cargo test --locked --offline -p librecompose-project-core
cargo test --locked --offline --release -p librecompose-project-core
```

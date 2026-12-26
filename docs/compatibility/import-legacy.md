# Guitar Pro 5 and 6 import

Choose a GP5 or GPX file and inspect the source format, reported omissions and
musical issues before accepting it. The editable subset covers one standard
six-string guitar, one staff and one voice with octave-down written notation.
The original file identifies the review. The accepted score uses the same
Rust note identities for notation, TAB and MIDI preview as the blank editor.

## Guitar Pro 6

The importer checks BCFS headers, allocation, directory entries and complete
sector ownership. It checks every BCFZ token against the declared decoded
size. A final literal can include one extra zero byte when it completes the
declared extent, and only zero padding can follow that token within its last
byte. The declared extent includes the header and every filesystem sector.
The pinned GP6 reader receives a deterministic uncompressed container with
only the checked GPIF payload. The review identifies omitted layout and
styles. When the GPIF carries a consistent version declaration, the importer
reports it. Otherwise the BCFS or BCFZ format identifies Guitar Pro 6.

An eligible GP6 score plays its explicit opening quarter-note tempo and
uniform dynamics. The editor recreates supported dynamic signs at note
attacks. The review discloses omitted tempo engraving and presentation differences. Unsupported effects and incompatible musical changes block editing.

## Guitar Pro 5

The verified binary versions are 5.00 and 5.10. A bounded check compares
ordinary stops, rests, notation rhythm, meter, key and opening tempo with the
pinned reader's projection. A zero opening tempo field leaves the project's
default tempo in place. The review discloses omitted page and label metadata
and MIDI instrument presentation. A written rest needs explicit rest status
and an empty string mask. Ordinary attacks need sounded strings. The last bar
may end with a verified ordinary gap, which the review reports as unfilled
time. An unused voice 2 may be absent or encoded as an empty placeholder.

Encoded ties are refused with their original beat and binary voice ordinals,
including orphaned continuations. Files with custom guitar setup, altered
playback, active additional voices, per-note dynamics or unsupported
techniques stay in review or are refused. This profile qualifies each file
from its own source fields.

## Verification

The [original controls](../../tests/fixtures/import/legacy/README.md) exercise
compressed and uncompressed GP6, both GP5 versions, source identity, malformed
containers, file conflicts, and unsupported GP5 cases. The Linux integration
suite exercises the real worker and desktop session, including explicit
acceptance, switching sessions, a fret edit, a MIDI preview plan, Save and
checked reopen. Native window and audible device checks require separate
evidence.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_legacy
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --test import_legacy
```

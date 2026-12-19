# Evidence from the two independent reviews

[Final findings](final-audit.md) · [Verification procedures](probes/final-checks.md) · [Current decisions](../adr/0003-foundations.md)

The public checkout includes the synthesis, working plan, source for selected experiments and selected synthetic results. The **19 December workspace archive** adds the original reports and raw logs. Their authoring paths, machine details and older instructions are preserved there for provenance. Use this index to locate the originals relative to `docs/research/` in that archive. The author's historic recommendations may differ from ADR 0003.

## First review

18 December 2026 · `independent-audit/`

- Read `README.md`, `executive-summary.md` and `final-review-response.md` together. The authors consolidated 260 observations into 39 risks. They gave a conditional start recommendation and challenged shared capture and plugin failure domains.
- `recommended-architecture.md` sections 1 and 6 show process lifetime and take finalization. The proposed startup scan considers unfinished takes. [The final audit](final-audit.md#take-closure-and-project-attachment) tests the missing case of a closed take whose project link has yet to commit.
- `musical-domain.md` covers harmonics, transposition, duplicate strings, repeat-aware ties and positioned attributes. The [synthetic guitar cases](independent-audit/probes/domain/alphatab-model-probe.log) support separating the physical stop from the sounding pitch.
- `timing-model.md` defines a proposed tolerance around half frames. See the [precision check](final-audit.md#time) for the stricter rule adopted for the first implementation.
- `engine-comparison.md` documents the mutable session, recorder, tempo and history inside a Tracktion Edit. A low-level scheduler can be assessed independently.
- `storage-and-durability.md` and `recording-and-recovery.md` distinguish recovery after process death from power-loss evidence. The 64-byte [journal prototype](independent-audit/probes/recording/journal_probe.c) checksums the accumulated prefix. A 128-byte format with interval checksums was a proposal.

## Re-audit

19 December 2026 · `audit-summary-review/`

Read `00-own-position.md`, `review.md`, `claim-verdicts.md` and the Russian `reaudit-summary.md`. The objection concerned accepting the first review's prescription wholesale. Both reviews support one Rust authority. They differ over when to build process isolation and how much to settle before the first note. N-27's claim about measured intermediate width was subsequently corrected in the [rerun](probes/final-checks.md). See the [MCP fixture](independent-audit/probes/mcp/README.md) for what the mock actually exercises.

## Registers

Original identifiers are preserved so a reviewer can trace an obligation without accepting a stale conclusion.

| Original under `independent-audit/` | Current interpretation |
|---|---|
| `risk-register.md` · R-01 to R-39 | [Which package must address each risk](final-audit.md#qualification) |
| `validation-plan.md` · V-01 to V-12 | [Required experiments](final-audit.md#qualification) and [external gates](../development.md#qualification-gates) |
| `decisions-required.md` · D-01 to D-15 | [Current decision register](../development.md#decisions-and-failure-responses) |
| `development-plan-review.md` | [Current sequence](../development.md#how-we-will-deliver) and [package dependencies](../development.md#integration-order) |

## Selected log extracts

- [Isolation timing](probes/isolation.txt) reproduces `audit-summary-review/probes/level1-exp15-and-iso.log` with trailing spaces removed.

- [Snapshot measurements](probes/snapshot-comparison.txt) reproduce lines 57–91 of `audit-summary-review/probes/level2-scaling-mcp.log`.
- [Recording errors and process exits](probes/capture-faults.txt) reproduce lines 1–54 of `audit-summary-review/probes/reaudit-rec-sto-te.log`.

The snippets describe synthetic fixtures on one machine. Real-time capacity, loss of power, signed installation, user plugins and model hearing remain separate checks.

# 0006 — macOS as the primary platform

21 December 2026 · Accepted by the owner · [Development plan](../development.md#platform-priority) · [Qualification gates](../development.md#qualification-gates)

## Decision

Design and test the main musician workflow first on **macOS on Apple Silicon (arm64)**. Linux x86_64 is the second target. Windows is an optional port. When time or hardware is limited, prioritize the Mac experience. The owner chose the Mac studio workflow as the reference for musicians who rely on native plugin windows, familiar keyboard shortcuts and reliable recording.

This prioritizes the two targets listed in [ADR 0001](0001-project-and-engine.md). Keep the Rust project model, command semantics, storage format and timing rules portable. Isolate OS-specific behavior in adapters so a future Windows port can reuse the same core.

## What changes

- Choose desktop interactions using [S2 and S4](../plan/editor.md#s2) evidence from the Mac, including keyboard navigation, notation and TAB entry, and focus returning from a plugin window.
- Prioritize [native hosting](../plan/audio.md#a2) and the [integrated studio test](../development.md#m1--integrated-studio-test) on Apple Silicon with CoreAudio. Verify the signed helper, permissions, native plugin UI and WebView on real hardware for G2.
- Give the macOS package (M4.2) first claim on release testing. Linux packaging (M4.1) can run in parallel. Keep the existing IDs and [release criteria](../plan/production.md#m4).

## Evidence

When a Mac is unavailable, continue portable work and record the missing Mac check. Keep results separate by platform and candidate revision. Linux results remain valid for the tested Linux setup. A macOS build alone gives compile evidence. Installed behavior requires a Mac run. A joint macOS and Linux release requires both platforms to pass their applicable checks on the same candidate.

Windows builds and tests are outside the current release criteria. If a Windows port is undertaken, verify its installed editor, audio, plugin and project workflows on Windows before claiming support.

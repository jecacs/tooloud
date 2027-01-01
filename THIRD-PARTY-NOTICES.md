# Third-party notices and research inputs

The [Too Loud Source License 1.0](LICENSE) applies only to original project material offered under it. It does not relicense third-party code, libraries, plugins, fonts, music, samples, fixtures or other content. Their own terms continue to apply, including to any copies or protected portions included in the repository or a distribution. Original material in `docs/research/` and `docs/archive/` retains its prior terms, except where separately licensed. The original AGPL text is preserved in [LICENSES/AGPL-3.0-only.txt](LICENSES/AGPL-3.0-only.txt). Previous valid AGPL grants remain intact.

The Rust workspace at the root has no external Cargo dependencies. The [desktop](#desktop) has its own packages and lock files. The following projects inform the design or are used by standalone research checks. Their upstream source checkouts, binaries, music, fonts and samples are external to this repository. Versions and exact source revisions for reproducing experiments are in the [probe guide](docs/research/probes/README.md). This research inventory does not establish licensing clearance for a product build.

| Project | Use | Upstream terms |
|---|---|---|
| JUCE 9.0.7 | Headless graph probe and native host baseline | [Module licensing and dependency inventory](https://github.com/juce-framework/JUCE/blob/9.0.7/LICENSE.md) |
| libsndfile 1.2.2 | Synthetic recording probe via system library | [License](https://github.com/libsndfile/libsndfile/blob/1.2.2/COPYING) |
| alphaTab 1.9.0 | Import and notation model probe with upstream test data read in place. The desktop also [draws with it](#desktop). | [Package metadata](https://github.com/CoderLine/alphaTab/blob/v1.9.0/packages/alphatab/package.json) |
| MCP TypeScript SDK 1.30.0 and Zod 4.4.3 | Mock stdio client and server | [SDK package](https://www.npmjs.com/package/@modelcontextprotocol/sdk/v/1.30.0), [Zod package](https://www.npmjs.com/package/zod/v/4.4.3) |
| rmcp 3.15.0 | Rust protocol source review | [Workspace metadata](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.15.0/Cargo.toml) |
| Tracktion Engine with its own JUCE 9.0.5 | Alternative engine investigation | [Engine license](https://github.com/Tracktion/tracktion_engine/blob/c942622832932beac381070d1e681441c8a4947e/LICENSE.md), [JUCE license](https://github.com/juce-framework/JUCE/blob/9.0.5/LICENSE.md) |
| Ardour 9.11 | Recording and recovery reference, LADSPA header for isolated Tracktion experiment | [Copying](https://github.com/Ardour/ardour/blob/9.11/COPYING) |

## Desktop

The desktop editor in [apps/desktop](apps/desktop/README.md) uses the packages below. Exact versions and checksums are in [package-lock.json](package-lock.json), the [lock file of the session](apps/desktop/session/Cargo.lock), the [lock file of the native window](apps/desktop/src-tauri/Cargo.lock), and the [standalone project storage lock file](crates/project-io/Cargo.lock). This table describes source dependencies. The inventory of a distribution depends on the artifact.

| Component | Where it is | Terms |
|---|---|---|
| alphaTab 1.9.0 | Draws the score in the window and reads the declared GP subset in a separate headless worker. | [MPL-2.0](https://github.com/CoderLine/alphaTab/blob/v1.9.0/LICENSE). Its license header requires a [visible credit](https://alphatab.net/docs/attribution). |
| TinySoundFont and SFZero, inside of the alphaTab script | In the window. The editor plays no sound with them. | MIT |
| Bravura, the music font inside of the alphaTab package | In the window, unchanged | [SIL Open Font License 1.1](https://github.com/CoderLine/alphaTab/blob/v1.9.0/packages/alphatab/font/bravura/Bravura-OFL.txt) |
| React and React DOM 19.3.1, scheduler 0.28.0 | In the window | MIT |
| Tauri API 2.13.0 | In the window | Apache-2.0 or MIT |
| Tauri 2.13.1 and its runtime crates (234 on Linux and 201 on macOS in the previously inspected `cargo tree -e normal` graphs) | In the native program | Mostly MIT or Apache-2.0. Five are under MPL-2.0: cssparser, cssparser-macros, dtoa-short, option-ext and selectors. |
| Serde 1.0.230 and serde_json 1.0.157 | In the Rust session and native score export request decoder | MIT or Apache-2.0 |
| quick-xml 0.42.0 and zip 9.10.0 | The Rust import worker reads XML and stored or deflated archive members. | MIT |
| flate2 1.1.11 and crc32fast 1.5.6 | Strict deflate stream and archive member checksum checks. | MIT or Apache-2.0 |
| base64 0.22.1 and sha2 0.10.9 | Import chunk decoding, source content identity and reviewed export digests. | MIT or Apache-2.0 |
| nix 0.32.0 | Linux import worker supervision and local export directory operations on Linux and macOS. | MIT |
| getrandom 0.4.4 | Fresh review tickets for local score export. | MIT or Apache-2.0 |
| SQLite | System library used by the desktop session and native application for project storage. The library version depends on the system environment. | [SQLite public-domain statement](https://www.sqlite.org/copyright.html). Verify the target system library and its accompanying notices for the artifact. |
| rusqlite 0.44.0 | Rust interface used by project storage. | MIT |
| libsqlite3-sys 0.41.0 | Rust bindings to SQLite's C API through rusqlite. The current configuration links system SQLite. | MIT |
| WebKitGTK 4.1 on Linux, WebKit on macOS | Belongs to the system and is not part of the program | Terms of the system |
| Verovio 6.5.0 | Only in the [renderer comparison](tests/renderer-comparison), never in the window | [LGPL-3.0](https://github.com/rism-digital/verovio/blob/version-6.5.0/COPYING.LESSER) |
| Vite, Vitest, TypeScript, Biome, Playwright Core, the Tauri command line and type packages | Named build and test tools | Their locked package metadata specifies MIT, Apache-2.0 or a choice of both. Transitive packages have their own terms. |
| lightningcss 1.33.0 and optional platform packages | Transitive Vite development dependency recorded in the npm lock file | MPL-2.0 |

What these terms ask of Too Loud:

- **alphaTab's credit stays visible.** Its drawings carry a small "♪ alphaTab.net" in every score of more than ten bars or more than two tracks. The editor shows a window of a long score, and the adapter keeps the credit there as in the whole score. Above a bar that is wider than the window it keeps the credit inside of the width of the window, so nobody has to scroll sideways to see it. The license header of 1.9.0 says that it must stay visible, and that hiding, covering or cropping it needs the permission of the maintainers. Whether this credit suits the product is [decision D-03](docs/development.md#decisions-and-failure-responses).
- **A new version of alphaTab is a new decision.** The [page about the credit](https://alphatab.net/docs/attribution) announces that a later release makes the credit a condition of a new license. Version 1.9.0 stays under MPL-2.0 with the header above.
- **MPL-2.0** asks us to tell everyone who gets the program that it contains alphaTab, and where [its source](https://github.com/CoderLine/alphaTab/tree/v1.9.0) is. Too Loud uses the published package without changes to its files. While the editor runs, its adapter [replaces some methods](docs/compatibility/s2-desktop-editor.md#what-the-adapter-takes-from-inside-alphatab) of alphaTab.
- **The font travels with its license.** The build puts `Bravura-OFL.txt` beside the window, `alphaTab-notice.txt` with the license header of alphaTab, and `licenses.md` with the terms of every JavaScript package in it.

Before the first distribution, also collect the notices of the Rust crates and give the user a way to read all of them in the program.

## JUCE before integration

Distributing a product incorporating JUCE 9 under the new project terms requires suitable separate terms from the JUCE vendor. No such entitlement is confirmed here. Review the [JUCE 9 licence agreement](https://juce.com/legal/juce-9-licence/) and [licensing options](https://juce.com/get-juce/) before product integration and distribution. Check the exact modules, bundled dependencies, distribution model and applicable obligations. The project license supplies no rights to JUCE or other third-party material.

## Distribution inventory

Before packaging, inventory actual linked and bundled components, transitive libraries, fonts, fixtures and assets. Confirm compatible rights for the intended distribution and carry the required notices with the build. Use user-installed test plugins and keep proprietary state and sample libraries private.

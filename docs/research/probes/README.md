# Reproducing the offline research

Run from the root of LibreCompose. These are standalone experiments. No project build, microphone, plugin, credentials or registered MCP client is required. Source trees are shallow research checkouts in the sibling directory `../librecompose-refs`. They are not vendored product dependencies.

| Directory | Snapshot | Commit |
|---|---|---|
| JUCE | 9.0.7 | `ae9ad0d7bc5f7a96d11c69b23c1560132aadb99a` |
| alphaTab | v1.9.0 | `9f1aa10460df1b326123d28a2222f7b20d081e61` |
| ardour | 9.11 | `4f6d47efb69fe3f3a9508084530af16869fd7c98` |
| tracktion_engine | develop snapshot, VERSION.md 3.5.0 | `c942622832932beac381070d1e681441c8a4947e` |
| tracktion_engine/modules/juce | Standalone checkout matching the JUCE gitlink, 9.0.5 | `7ff644f65d7daa1428c34b9738ebb5c449dc9172` |
| mcp-rust-sdk | rmcp-v3.15.0, source inspection only | `64dcfe7ca0ced60b010613888101f01bbfc8cf04` |

See [the final verification](final-checks.md) for the 19 December reruns and new timing and take-recovery fixtures. The Rust SDK mock used the published crate from the offline cache separately from the sibling checkout.

## MCP

Node 26.15.0, official TypeScript SDK 1.30.0 and Zod 4.4.3. The run used cached npm archives in a temporary directory. A normal networked reproduction can use the following commands. The client and server use POSIX pipes because a direct child stdin hit an early EOF in this environment.

```sh
(
  set -eu
  work=$(mktemp -d)
  trap 'rm -rf -- "$work"' EXIT
  cp docs/research/probes/mcp_probe.mjs "$work/"
  npm install --prefix "$work" --ignore-scripts --no-audit --no-fund @modelcontextprotocol/sdk@1.30.0 zod@4.4.3
  node "$work/mcp_probe.mjs"
)
```

Four tools on a mock document passed proposal isolation, linked note/TAB identity, stale rejection and exact synthetic WAV sample and metric checks. The SDK reports 2025-11-25 as its latest protocol. See [AI-first design](../ai-first-mcp.md) for the separate listening observation.

## Notation

The first run used the registry tarball below, verified against the npm SHA-512 integrity value. Fixtures are read directly from the matching upstream alphaTab checkout. No third-party score files are copied into LibreCompose.

```sh
(
  set -eu
  work=$(mktemp -d)
  trap 'rm -rf -- "$work"' EXIT
  curl -fsSL https://registry.npmjs.org/@coderline/alphatab/-/alphatab-1.9.0.tgz -o "$work/alpha.tgz"
  test "$(openssl dgst -sha512 -binary "$work/alpha.tgz" | openssl base64 -A)" = "pG/Um03DdiTW7i9KR+rPTRRnzIW5oJBWs67altBXtCkxGvUG1RuvkgRTZO3GIaOD2vATjcw+5OevMZl9I2/T+Q=="
  tar -xzf "$work/alpha.tgz" -C "$work" package/dist/alphaTab.core.mjs
  node docs/research/probes/notation_probe.mjs "$work/package/dist/alphaTab.core.mjs"
)
```

Six checks passed. They cover one MusicXML pitch example, GP5 and GP7 linked views, GP8 tempo changes, MXL metadata and blank model mutation. No renderer or playback is involved.

## JUCE graph

```sh
CXX=clang++ bash docs/research/probes/run_graph_probe.sh
```

The script also accepts a JUCE directory as its first argument. It compiles headless JUCE 9.0.7 modules in temporary storage and removes the binary on exit. On Clang 23.1.7 all 20 dry plus delayed impulse runs matched every sample exactly. The probe disables VST3 and never opens a device.

### Playhead and allocator observations

17 December 2026 · Linux x86_64 · Clang 23.1.7 · JUCE 9.0.7 at the revision above. The default probe also runs an offline pass-through processor at 48 kHz prepared for 256 frames. One call with 600 frames exercises internal subdivision. The control explicitly calls the graph three times and supplies the sample position of each block. Both preserve all 600 input samples exactly.

| Input to graph | Processor block lengths | Processor sample positions |
|---|---|---|
| One oversized call | 256, 256, 88 | 1000, 1000, 1000 |
| Explicit caller split | 256, 256, 88 | 1000, 1256, 1512 |

Only the control must report the expected positions. An upstream fix to internal subdivision should not fail the test. The playhead provides sample position only. The test does not check PPQ, real timestamps, MIDI or plugins.

For an optional count of allocator calls on Linux with a GNU-compatible linker, run

```sh
TRACE_HEAP=1 CXX=clang++ bash docs/research/probes/run_graph_probe.sh
```

With no warmup, the oversized graph call made one wrapped `calloc` and one wrapped `malloc` call. For explicit splitting, the first 256-frame call made one `calloc`, the second made no observed calls, and the final 88-frame call made one `malloc`. No `realloc` was observed. Counts are diagnostic, with no pass threshold. The trace wraps linked references to these three functions on the processing thread only during the playhead comparison. It cannot establish total allocated bytes, call sites, shared-library behavior, absence of other allocators or actual realtime performance. See [the resulting integration checks](../../adr/0002-architecture-check.md#engine-ownership-and-callbacks).

## Tracktion Engine

The upstream TestRunner required a workaround on this Linux toolchain. Clang 23 rejected the doctest `__COUNTER__` warning under `-Werror`. After demoting that warning, both libstdc++ 16 and 15.3 failed to default-construct AudioClipPlayhead. Only the disposable source copy received an explicit initializer in [tracktion_AudioClipBase.h](https://github.com/Tracktion/tracktion_engine/blob/c942622832932beac381070d1e681441c8a4947e/modules/tracktion_engine/model/clips/tracktion_AudioClipBase.h#L49-L56). The TestRunner additionally needed the LADSPA API header. The sibling Ardour checkout supplied it. CMake 4.4.2 and Ninja 1.13.2 came from CLion and were absent from the default PATH.

Equivalent steps for the isolated build are below. Set PATH to CMake, Ninja and Clang first. The nested JUCE checkout must match the gitlink above.

```sh
(
  set -eu
  work=$(mktemp -d)
  trap 'rm -rf -- "$work"' EXIT
  mkdir -p "$work"/{home,include,config,cache,data,runtime,run}
  chmod 700 "$work/runtime"
  cp -a ../librecompose-refs/tracktion_engine "$work/src"
  cp ../librecompose-refs/ardour/libs/ardour/ardour/ladspa.h "$work/include/"
  sed -i 's/std::atomic<State> state;/std::atomic<State> state { State{} };/' "$work/src/modules/tracktion_engine/model/clips/tracktion_AudioClipBase.h"
  export HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache"
  export XDG_DATA_HOME="$work/data" XDG_RUNTIME_DIR="$work/runtime" TMPDIR="$work/run"
  export CMAKE_BUILD_PARALLEL_LEVEL=4
  cmake -S "$work/src" -B "$work/build" -G Ninja -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++ \
    -DCMAKE_BUILD_TYPE=Release '-DCMAKE_CXX_FLAGS_RELEASE=-O0 -g0 -DNDEBUG -Wno-error=c2y-extensions' \
    '-DCMAKE_C_FLAGS_RELEASE=-O0 -g0 -DNDEBUG' -DTE_ADD_EXAMPLES=ON
  CPLUS_INCLUDE_PATH="$work/include" cmake --build "$work/build" --target TestRunner --parallel 4
  cd "$work/run"
  unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
  JACK_NO_START_SERVER=1 timeout -k 5s 90s "$work/build/examples/TestRunner/TestRunner_artefacts/Release/TestRunner" \
    --no-juce-tests '--test-case=WaveInputDevice:*,Renderer multichannel export,Multichannel aux send and return' --no-colors=true
)
```

Run the above block with Bash. The patched runner passed 12 tests and 70 assertions. 470 cases were skipped. The simulated audio device exercised input/output latency, loopback correction and multichannel recording. ALSA MIDI enumeration reported unavailable /dev/snd/seq. No real device, external plugin or live monitoring was tested. The unoptimized experimental build gives no realtime performance evidence.

## Offline recording file probe

This standalone libsndfile experiment writes one second of six-channel synthetic audio at 48 kHz. It opens no audio device. The layout matches the channel count and sample rate observed for MOTU M6, without testing the interface or recording live input.

Run from the LibreCompose project directory. A C++20 compiler and libsndfile development files are required.

```sh
c++ -std=c++20 -O2 -Wall -Wextra -Wpedantic -Werror \
  docs/research/probes/recording_probe.cpp \
  $(pkg-config --cflags --libs sndfile) -o /tmp/librecompose-recording-probe
/tmp/librecompose-recording-probe
```

The probe creates a unique directory under `/tmp` and removes its generated WAV files after successful verification. Pass `--keep` to retain them. Failed verification retains its own artifacts. The executable remains in `/tmp`.

It uses variable write sizes of 64, 127, 256, 511, 1,024, 17 and 128 frames. It writes deterministic signed 24-bit values through `sf_writef_int`, and exactly representable normalized float values through `sf_writef_float`. Each physical payload and every decoded sample are checked for exact equality. All cases disable automatic header updates and explicitly sync the written data at the end.

| Case | Writer action |
|---|---|
| Closed | Write 48,000 frames, sync and call `sf_close`. |
| Abrupt | Write 48,000 frames, sync, then call `_exit` in a child without closing the file. |
| Checkpoint | At 16,384 frames call `SFC_UPDATE_HEADER_NOW` and sync, continue to 48,000, sync, then call `_exit` without another header update or close. |

Observed on Linux with libsndfile 1.2.2, 16 December 2026

| Format | Case | Written frames | Physical frames | Header frames | Frames returned by libsndfile |
|---|---|---|---|---|---|
| PCM24 WAV | Closed | 48,000 | 48,000 | 48,000 | 48,000 |
| PCM24 WAV | Abrupt | 48,000 | 48,000 | 0 | 48,000 |
| PCM24 WAV | Checkpoint | 48,000 | 48,000 | 16,384 | 16,384 |
| FLOAT WAV | Closed | 48,000 | 48,000 | 48,000 | 48,000 |
| FLOAT WAV | Abrupt | 48,000 | 48,000 | 0 | 48,000 |
| FLOAT WAV | Checkpoint | 48,000 | 48,000 | 16,384 | 16,384 |

All six files contained the expected exact samples in their full physical payload. Every sample returned by the normal decoder was also exact. The zero-length data header triggered libsndfile's fallback to available file bytes. A stale nonzero data length limited normal reads to the checkpoint, leaving 31,616 physically present frames beyond that declared range. Other readers may behave differently.

The warning-clean optimized build passed. An AddressSanitizer and UndefinedBehaviorSanitizer build also passed with `ASAN_OPTIONS=detect_leaks=0`. LeakSanitizer could not run in this traced execution environment and reported its ptrace limitation on the first attempt.

Periodic header updates and data sync alone do not describe how to recover the tail of an interrupted recording. A recorder needs a separately recoverable account of its committed media and a recovery path that validates file payload and repairs headers when appropriate. For these generated files, all data was synced before process exit. This probe does not test torn writes, power loss, disk failure, full disks, large-file formats, recording queues, realtime timing, latency compensation, plugin crashes, USB behavior or macOS.

Local API documentation used for the experiment is installed under `/usr/share/doc/libsndfile/command.md` for `SFC_UPDATE_HEADER_NOW` and `SFC_SET_UPDATE_HEADER_AUTO`, and `/usr/share/doc/libsndfile/api.md` for `sf_write_sync`. Header update and filesystem sync are separate operations. Calls that write headers or sync a filesystem belong outside a realtime audio callback.

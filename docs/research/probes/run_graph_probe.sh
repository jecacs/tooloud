#!/usr/bin/env bash
set -euo pipefail

# Build in temporary storage against the read-only reference checkout.
# Usage: bash docs/research/probes/run_graph_probe.sh [JUCE_DIRECTORY]
# Optional Linux linker trace: TRACE_HEAP=1 CXX=clang++ bash docs/research/probes/run_graph_probe.sh
probe_directory=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
project_directory=$(cd -- "$probe_directory/../../.." && pwd)
juce_directory=${1:-"$project_directory/../librecompose-refs/JUCE"}
modules_directory="$juce_directory/modules"
compiler=${CXX:-c++}
heap_trace_flags=()
if [[ ${TRACE_HEAP:-0} == 1 ]]; then
    if [[ $(uname -s) != Linux ]]; then
        echo 'TRACE_HEAP=1 requires Linux and a linker supporting GNU --wrap.' >&2
        exit 1
    fi
    heap_trace_flags=(-DGRAPH_PROBE_TRACE_HEAP=1 -Wl,--wrap=malloc,--wrap=calloc,--wrap=realloc)
fi
build_directory=$(mktemp -d /tmp/librecompose-graph-probe.XXXXXXXX)
trap 'rm -rf -- "$build_directory"' EXIT

test -f "$modules_directory/juce_audio_processors_headless/juce_audio_processors_headless.cpp"
"$compiler" --version | head -n 1
if git -C "$juce_directory" rev-parse --verify HEAD >/dev/null 2>&1; then
    git -C "$juce_directory" rev-parse HEAD
fi

"$compiler" -std=c++17 -O1 -DNDEBUG -DJUCE_GLOBAL_MODULE_SETTINGS_INCLUDED=1 \
    -DJUCE_USE_CURL=0 -DJUCE_WEB_BROWSER=0 -DJUCE_PLUGINHOST_VST3=0 \
    "${heap_trace_flags[@]}" \
    -I"$modules_directory" \
    "$probe_directory/graph_probe.cpp" \
    "$modules_directory/juce_core/juce_core.cpp" \
    "$modules_directory/juce_core/juce_core_CompilationTime.cpp" \
    "$modules_directory/juce_events/juce_events.cpp" \
    "$modules_directory/juce_audio_basics/juce_audio_basics.cpp" \
    "$modules_directory/juce_audio_processors_headless/juce_audio_processors_headless.cpp" \
    -pthread -ldl -lrt -lz -o "$build_directory/graph_probe"

"$build_directory/graph_probe"

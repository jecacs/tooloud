#!/usr/bin/env bash
# Usage: run_cases.sh <path-to-ffi_host> <label>   (prints one block per case with exit status)
set -u
ulimit -c 0  # no core files from the intentional aborts
host=$1 label=${2:-}
for c in layout sum panic_guarded panic_unguarded panic_c_unwind_catch_rethrow \
         panic_c_unwind_catch_swallow panic_c_unwind_uncaught cpp_throw_through_unwind \
         cpp_throw_through_extern_c cpp_throw_into_catch_unwind; do
    echo "=== [$label] case $c"
    out=$(timeout 20s "$host" "$c" 2>&1); rc=$?
    printf '%s\n' "$out" | grep -v -E '^note: run with|^\s*$' | sed 's/^/    /'
    if [ $rc -gt 128 ]; then echo "    exit: signal $((rc-128)) ($(kill -l $((rc-128))))"; else echo "    exit: $rc"; fi
done

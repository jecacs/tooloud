#!/usr/bin/env bash
# Read-only development preflight. Supports Bash 3.2 and newer.
set -u

script_directory=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P) || exit 1
project_directory=$(CDPATH= cd -- "$script_directory/.." && pwd -P) || exit 1
cd -- "$project_directory" || exit 1
missing_required=0

# A missing rustup toolchain must remain a diagnostic, without installation.
export RUSTUP_AUTO_INSTALL=0
export NPM_CONFIG_UPDATE_NOTIFIER=false

report_command() {
    local requirement=$1 command_name=$2 version_output
    if ! command -v "$command_name" >/dev/null 2>&1; then
        printf 'MISSING %s\n' "$command_name"
        if [ "$requirement" = required ]; then missing_required=1; fi
        return
    fi
    if version_output=$("$command_name" --version 2>&1); then
        printf 'OK %-14s %s\n' "$command_name" "$(printf '%s\n' "$version_output" | sed -n '1p')"
    else
        printf 'UNAVAILABLE %s\n' "$command_name"
        if [ "$requirement" = required ]; then missing_required=1; fi
    fi
}

report_package() {
    local package_name=$1 success_label=${2:-$1} package_version
    if command -v pkg-config >/dev/null 2>&1 &&
        package_version=$(pkg-config --modversion "$package_name" 2>/dev/null); then
        printf 'OK %s %s\n' "$success_label" "$package_version"
    else
        printf 'MISSING %s development files (pkg-config)\n' "$package_name"
    fi
}

printf 'LibreCompose development preflight\n\nRequired Rust tools\n'
for tool in rustc cargo rustfmt cargo-fmt cargo-clippy; do
    report_command required "$tool"
done
if command -v rustc >/dev/null 2>&1 && rust_version=$(rustc --version 2>/dev/null); then
    case "$rust_version" in
        'rustc 1.100.1'|'rustc 1.100.1 '*) ;;
        *) printf 'ADVISORY Rust 1.100.1 is the recorded development baseline\n' ;;
    esac
fi

printf '\nOptional native and offline research tools\n'
for tool in c++ cmake ninja pkg-config; do
    report_command optional "$tool"
done
report_package sndfile
platform=$(uname -s)
if [ "$platform" = Linux ]; then report_package alsa; fi

printf '\nOptional desktop tools\n'
for tool in node npm; do
    report_command optional "$tool"
done
report_package sqlite3 'SQLite development metadata (pkg-config)'
case "$platform" in
    Linux)
        report_command optional /usr/bin/node
        report_command optional /usr/bin/prlimit
        report_package webkit2gtk-4.1
        report_package gtk+-3.0
        ;;
    Darwin)
        if command -v xcode-select >/dev/null 2>&1 &&
            developer_directory=$(xcode-select -p 2>/dev/null); then
            printf 'OK Apple developer tools %s\n' "$developer_directory"
        else
            printf 'MISSING Apple developer tools\n'
        fi
        ;;
    *) printf 'ADVISORY Desktop prerequisites are documented for macOS and Linux\n' ;;
esac

printf '\nOptional research checkouts (HEAD comparison)\n'
pins_document="$project_directory/docs/research/probes/README.md"
if [ ! -f "$pins_document" ]; then
    printf 'MISSING docs/research/probes/README.md for reference pins\n'
elif ! command -v git >/dev/null 2>&1; then
    printf 'MISSING git for reference inspection\n'
else
    # Read the recorded commit table instead of maintaining a second pin list.
    awk -F '|' '
        {
            directory = $2; commit = $4
            gsub(/^[ \t]+|[ \t]+$/, "", directory)
            gsub(/[ \t`]/, "", commit)
            if (length(commit) == 40 && commit !~ /[^0-9a-f]/)
                print directory "|" commit
        }
    ' "$pins_document" | while IFS='|' read -r directory expected_commit; do
        checkout="$project_directory/../librecompose-refs/$directory"
        if [ ! -d "$checkout" ]; then
            printf 'MISSING %s\n' "$directory"
            continue
        fi
        checkout=$(CDPATH= cd -- "$checkout" && pwd -P) || continue
        repository_root=$(git -C "$checkout" rev-parse --show-toplevel 2>/dev/null) || repository_root=
        # A parent repository must not be mistaken for this reference checkout.
        if [ "$repository_root" != "$checkout" ]; then
            printf 'UNAVAILABLE %s is not a standalone Git checkout\n' "$directory"
            continue
        fi
        actual_commit=$(git -C "$checkout" rev-parse --verify HEAD 2>/dev/null) || actual_commit=
        if [ "$actual_commit" = "$expected_commit" ]; then
            printf 'MATCH %s %s\n' "$directory" "$actual_commit"
        else
            printf 'MISMATCH %s HEAD %s expected %s\n' "$directory" "${actual_commit:-unknown}" "$expected_commit"
        fi
    done
fi

if [ "$missing_required" -ne 0 ]; then
    printf '\nRequired Rust tools are unavailable\n'
    exit 1
fi
printf '\nRequired Rust tools are available. Optional findings do not block the Rust baseline.\n'

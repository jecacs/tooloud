#!/usr/bin/env bash
# Runs a command on a desktop of its own that no screen shows:
#
#   headless.sh COMMAND ...
#
# The command cannot open a window on the desktop of the user, take its focus
# or reach the network. Its settings and caches go into a folder that is gone
# afterwards, and every process that it started ends with it.
#
# KWin draws into memory. Hyprland runs inside of it, because hyprctl can send
# real keys and move the focus. Needs bubblewrap, kwin_wayland and Hyprland.
set -euo pipefail

if [ "${1:-}" != --inside ]; then
  desk="$(mktemp --directory)"
  trap 'rm -rf "$desk"' EXIT
  mkdir --mode=700 "$desk/run" "$desk/home"
  bwrap --dev-bind / / --bind "$desk/run" "$XDG_RUNTIME_DIR" --tmpfs /tmp/.X11-unix \
    --unshare-net --unshare-ipc --unshare-pid --proc /proc --die-with-parent \
    --unsetenv DISPLAY --unsetenv WAYLAND_DISPLAY --unsetenv DBUS_SESSION_BUS_ADDRESS \
    --setenv XDG_CONFIG_HOME "$desk/home" --setenv XDG_CACHE_HOME "$desk/home" \
    --setenv XDG_DATA_HOME "$desk/home" --setenv XDG_STATE_HOME "$desk/home" \
    -- "$0" --inside "$@"
  exit
fi
shift

run="$XDG_RUNTIME_DIR"
until_true() {
  for _ in $(seq 100); do
    "$@" >/dev/null 2>&1 && return
    sleep 0.1
  done
  tail -n 20 "$run"/*.log >&2
  echo "The headless desktop did not start: $*" >&2
  exit 1
}

kwin_wayland --virtual --width 1600 --height 1000 --no-lockscreen --socket outer >"$run/kwin.log" 2>&1 &
until_true test -S "$run/outer"

# The size is the one of test/cost.ts, so the numbers can be compared.
cat >"$run/hyprland.lua" <<'LUA'
hl.monitor({ output = "", mode = "1360x820@60", position = "auto", scale = 1 })
hl.config({
  general = { gaps_in = 0, gaps_out = 0, border_size = 0 },
  decoration = { rounding = 0, shadow = { enabled = false }, blur = { enabled = false } },
  animations = { enabled = false },
  misc = { disable_hyprland_logo = true, disable_splash_rendering = true },
  input = { follow_mouse = 0, resolve_binds_by_sym = true },
})
hl.bind("ALT + Tab", hl.dsp.window.cycle_next())
LUA
WAYLAND_DISPLAY=outer HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_SD_NOTIFY=1 \
  Hyprland --config "$run/hyprland.lua" >"$run/hyprland.log" 2>&1 &
until_true compgen -G "$run/hypr/*/.socket.sock"
HYPRLAND_INSTANCE_SIGNATURE="$(basename "$run"/hypr/*)"
export HYPRLAND_INSTANCE_SIGNATURE
until_true test -S "$run/wayland-1"
export WAYLAND_DISPLAY=wayland-1
until_true hyprctl dismissnotify

"$@"

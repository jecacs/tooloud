#!/usr/bin/env bash
# Runs a command on a desktop of its own that no screen shows:
#
#   headless.sh [--software] COMMAND ...
#
# The command cannot open a window on the desktop of the user, take its focus
# or reach the network. Its settings and caches go into a folder that is gone
# afterwards, and every process that it started ends with it.
#
# KWin draws into memory. Hyprland runs inside of it, because hyprctl can send
# real keys and move the focus. Needs bubblewrap, kwin_wayland and Hyprland.
# --software runs KWin and a private software XWayland display with physical
# devices hidden. Its checks drive the WebView through WebDriver.
set -euo pipefail

if [ "${1:-}" != --inside ]; then
  mode=hyprland
  if [ "${1:-}" = --software ]; then
    mode=software
    shift
  fi
  desk="$(mktemp --directory)"
  trap 'rm -rf "$desk"' EXIT
  mkdir --mode=700 "$desk/run" "$desk/home"
  if [ "$mode" = software ]; then
    devices=(--ro-bind / / --bind /tmp /tmp --dev /dev --tmpfs /run --bind "$desk/run" /run/too-loud
      --unsetenv XAUTHORITY
      --setenv XDG_RUNTIME_DIR /run/too-loud --setenv LIBGL_ALWAYS_SOFTWARE 1
      --setenv WEBKIT_DISABLE_DMABUF_RENDERER 1 --setenv TOO_LOUD_WEBVIEW_KEYS webdriver)
  else
    devices=(--dev-bind / / --bind "$desk/run" "$XDG_RUNTIME_DIR")
  fi
  bwrap "${devices[@]}" --tmpfs /tmp/.X11-unix \
    --unshare-net --unshare-ipc --unshare-pid --proc /proc --die-with-parent \
    --unsetenv DISPLAY --unsetenv WAYLAND_DISPLAY --unsetenv WAYLAND_SOCKET \
    --unsetenv DBUS_SESSION_BUS_ADDRESS --unsetenv DBUS_SYSTEM_BUS_ADDRESS \
    --setenv XDG_CONFIG_HOME "$desk/home" --setenv XDG_CACHE_HOME "$desk/home" \
    --setenv XDG_DATA_HOME "$desk/home" --setenv XDG_STATE_HOME "$desk/home" \
    -- "$0" --inside "$mode" "$@"
  exit
fi
shift
mode="$1"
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

if [ "$mode" = software ]; then
  # KWin's virtual Wayland seat exposes a keyboard but no pointer without a
  # physical device. Software XWayland gives WebDriver both input devices.
  ulimit -c 0
  export WAYLAND_DISPLAY=outer
  Xwayland -displayfd 3 -noreset -nolisten tcp -glamor off -extension GLX -geometry 1360x820 \
    3>"$run/x-display" >"$run/xwayland.log" 2>&1 &
  xwayland=$!
  trap 'kill "$xwayland" 2>/dev/null || true' EXIT
  until_true test -s "$run/x-display"
  read -r display < "$run/x-display"
  until_true test -S "/tmp/.X11-unix/X$display"
  DISPLAY=":$display" GDK_BACKEND=x11 "$@"
  exit
fi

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

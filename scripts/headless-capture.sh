#!/usr/bin/env bash
# For a disposable Linux container only. Never connect to the host desktop.
set -euo pipefail
if [[ $EUID == 0 || -n ${WAYLAND_DISPLAY:-} || -n ${DISPLAY:-} || -n ${DBUS_SESSION_BUS_ADDRESS:-} ]]; then
    echo "Run as a regular user in a fresh container without a desktop." >&2
    exit 1
fi
case ${1:-} in
    "") export RECORD=1 ;;
    --shot-only) export RECORD=0 ;;
    *) echo "Usage: $0 [--shot-only]" >&2; exit 2 ;;
esac
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export XDG_CACHE_HOME=$root/cache XDG_DATA_HOME=$root/data HOME=$root XDG_RUNTIME_DIR=$root XDG_CONFIG_HOME=$root/config
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1
export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
mkdir -p "$XDG_CONFIG_HOME/xdg-desktop-portal-wlr" "$root/out"
printf '[screencast]\nchooser_type=none\n' > "$XDG_CONFIG_HOME/xdg-desktop-portal-wlr/config"
cat > "$root/sway.conf" <<'SWAY'
xwayland disable
output HEADLESS-1 mode 800x600
SWAY
timeout 90 dbus-run-session -- bash -euo pipefail <<'SESSION'
trap 'jobs -pr | xargs -r kill 2>/dev/null || true' EXIT
sway -c "$HOME/sway.conf" &
for _ in {1..100}; do
    for sock in "$XDG_RUNTIME_DIR"/wayland-*; do
        if [[ -S $sock ]]; then export WAYLAND_DISPLAY=${sock##*/}; break 2; fi
    done
    sleep .1
done
: "${WAYLAND_DISPLAY:?sway failed to start}"
dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE
pipewire &
wireplumber &
for _ in {1..100}; do
    if pw-cli info 0 >/dev/null 2>&1; then break; fi
    sleep .1
done
/usr/libexec/xdg-desktop-portal-wlr &
gdbus wait --session --timeout 8 org.freedesktop.impl.portal.desktop.wlr
/usr/libexec/xdg-desktop-portal &
gdbus wait --session --timeout 15 org.freedesktop.portal.Desktop
# Give the synthetic host app permission only in this disposable session.
gdbus call --session --dest org.freedesktop.impl.portal.PermissionStore \
    --object-path /org/freedesktop/impl/portal/PermissionStore \
    --method org.freedesktop.impl.portal.PermissionStore.SetPermission \
    screenshot true screenshot "''" "['yes']"
# The first headless frame can have a zero timestamp, followed by compositor
# uptime. Avoid waiting for that jump before Pinakin timestamps incoming frames.
mkdir -p "$XDG_CONFIG_HOME/pipewire/client.conf.d"
echo 'stream.properties = { stream.is-live = false node.always-process = true }' > "$XDG_CONFIG_HOME/pipewire/client.conf.d/90-headless.conf"
pinakin daemon &
for _ in {1..100}; do
    if pinakin status | grep 'daemon: running' >/dev/null; then break; fi
    sleep .1
done
pinakin status | grep 'daemon: running' >/dev/null
# Keep frames changing so the last video timestamp tracks the recording.
SDL_VIDEODRIVER=wayland SDL_RENDER_DRIVER=software ffplay -loglevel error -nostats \
    -f lavfi -i testsrc2=size=640x480:rate=15 &
pattern=$!
sleep 1
kill -0 "$pattern"
pinakin shot --dir "$HOME/out" --format png
png=("$HOME"/out/*.png)
test -s "${png[0]}"
size=$(ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height -of csv=p=0 "${png[0]}")
echo "Screenshot: $size"
[[ $size == png,800,600 ]]
if [[ $RECORD == 0 ]]; then exit 0; fi
pinakin toggle --dir "$HOME/out"
sleep 3
pinakin toggle
video=("$HOME"/out/*.mp4)
test -s "${video[0]}"
seconds=$(ffprobe -v error -select_streams v:0 -show_entries stream=duration -of csv=p=0 "${video[0]}")
echo "Video duration: $seconds"
awk -v s="$seconds" 'BEGIN {exit !(s >= 2.5 && s <= 4)}'
# A repeated still frame can have the right duration. Check for motion too.
ffmpeg -v error -xerror -i "${video[0]}" -map 0:v:0 -vf fps=2 -f framecrc - |
    awk -F, '/^0,/ { frames[$6] = 1 } END { if (length(frames) < 3) {
        print "Expected at least three distinct frames" > "/dev/stderr"; exit 1
    } }'
SESSION

#!/bin/bash
# kitty.sh <program> <folder> <address> <step>…: uses Ocelot in a real Kitty that nobody sees. A step is keys for xdotool,
# "wait SECONDS", "shot NAME", "type TEXT", "wheel X Y STEPS", "click X Y" or "move X Y".
# OCELOT_HOME is a folder with data to start with, and SETTINGS has lines for the settings.
bin=$1; D=$2; url=$3; shift 3; mkdir -p "$D"
n=$((90 + RANDOM % 800)); T=$(mktemp -d /tmp/kitty-XXXX); mkdir -m 700 "$T/run"; [ -n "$OCELOT_HOME" ] && cp -r "$OCELOT_HOME/." "$T/"
[ -n "$SETTINGS" ] && mkdir -p "$T/.config/ocelot" && echo "$SETTINGS" >"$T/.config/ocelot/settings"
# Nothing of the user's own session, see the note on tests in the README of this folder.
E="env -i PATH=/usr/bin:/bin HOME=$T XDG_RUNTIME_DIR=$T/run DISPLAY=:$n LANG=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 DBUS_SESSION_BUS_ADDRESS=disabled:"
$E Xvfb :$n -screen 0 1200x800x24 >/dev/null 2>&1 & X=$!
sleep 0.7
$E kitty --config NONE -o font_size=11 -o initial_window_width=1200 -o initial_window_height=800 -o remember_window_size=no -o cursor_blink_interval=0 "$bin" "$url" >"$T/log" 2>&1 & K=$!
sleep 2.5
for s in "$@"; do set -- $s; case $1 in
 wait) sleep "$2";; shot) $E import -window root "$D/$2.png";; type) $E xdotool type "${s#type }";;
 wheel) b=5; m=$4; [ "$4" -lt 0 ] && { b=4; m=$((-$4)); }; $E xdotool mousemove "$2" "$3" click --repeat "$m" --delay 30 $b;;
 click) $E xdotool mousemove "$2" "$3" click 1;; move) $E xdotool mousemove "$2" "$3";; *) $E xdotool key --delay 40 $s;; esac; sleep 0.25; done
kill $K $X 2>/dev/null; wait $K $X 2>/dev/null; head -c 300 "$T/log"; rm -rf "$T"

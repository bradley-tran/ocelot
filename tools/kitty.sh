#!/bin/bash
# kitty.sh <program> <folder> <address> <step>…: uses Ocelot in a real Kitty that nobody sees. A step is keys for xdotool,
# "wait SECONDS", "shot NAME", "type TEXT", "wheel X Y STEPS", "click X Y" or "move X Y".
# TERMINAL=ghostty or TERMINAL=rio uses one of these instead. Rio also needs KWin and Xwayland, and only its first "shot" can
# be trusted: later ones may still show the same as that.
# OCELOT_HOME is a folder with data to start with, and SETTINGS has lines for the settings.
bin=$1; D=$2; url=$3; shift 3; mkdir -p "$D"
n=$((90 + RANDOM % 800)); T=$(mktemp -d /tmp/kitty-XXXX); mkdir -m 700 "$T/run"; [ -n "$OCELOT_HOME" ] && cp -r "$OCELOT_HOME/." "$T/"
[ -n "$SETTINGS" ] && mkdir -p "$T/.config/ocelot" && echo "$SETTINGS" >"$T/.config/ocelot/settings"
# Nothing of the user's own session, see the note on tests in the README of this folder.
E="env -i PATH=/usr/bin:/bin HOME=$T XDG_RUNTIME_DIR=$T/run DISPLAY=:$n LANG=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 DBUS_SESSION_BUS_ADDRESS=disabled:"
W=
if [ "$TERMINAL" = rio ]; then
 # Xvfb has nothing that Rio can draw with, but a desktop of KWin's that is only in memory has.
 $E DBUS_SYSTEM_BUS_ADDRESS=disabled: kwin_wayland --virtual --width 1200 --height 800 --no-lockscreen --no-global-shortcuts --no-kactivities --socket hidden >/dev/null 2>&1 & W=$!
 sleep 1.5
 $E WAYLAND_DISPLAY=hidden Xwayland :$n -geometry 1200x800 >/dev/null 2>&1 & X=$!
 sleep 0.5
else
 $E Xvfb :$n -screen 0 1200x800x24 >/dev/null 2>&1 & X=$!
fi
sleep 0.7
case ${TERMINAL:-kitty} in
 kitty) set_up=(kitty --config NONE -o font_size=11 -o initial_window_width=1200 -o initial_window_height=800 -o remember_window_size=no -o cursor_blink_interval=0);;
 ghostty) set_up=(ghostty --config-default-files=false --gtk-single-instance=false --font-size=11 --window-decoration=none --window-padding-x=0 --window-padding-y=0
  --window-width=133 --window-height=40 --confirm-close-surface=false --cursor-style-blink=false --background=000000 --foreground=dddddd --shell-integration=none -e);;
 rio) mkdir -p "$T/.config/rio"; printf 'confirm-before-quit = false\n[fonts]\nsize = 15\n[window]\nwidth = 1200\nheight = 800\ndecorations = "Disabled"\n[navigation]\nmode = "Plain"\n' >"$T/.config/rio/config.toml"
  set_up=(rio -e);;
esac
$E GDK_BACKEND=x11 GSK_RENDERER=cairo "${set_up[@]}" "$bin" "$url" >"$T/log" 2>&1 & K=$!
sleep 2.5
# There is no window manager that would give it the keys.
[ "$TERMINAL" = rio ] && $E xdotool search --onlyvisible --class rio windowfocus 2>/dev/null
for s in "$@"; do set -- $s; case $1 in
 wait) sleep "$2";; shot) $E import -window root "$D/$2.png";; type) $E xdotool type "${s#type }";;
 wheel) b=5; m=$4; [ "$4" -lt 0 ] && { b=4; m=$((-$4)); }; $E xdotool mousemove "$2" "$3" click --repeat "$m" --delay 30 $b;;
 click) $E xdotool mousemove "$2" "$3" click 1;; move) $E xdotool mousemove "$2" "$3";; *) $E xdotool key --delay 40 $s;; esac; sleep 0.25; done
kill $K 2>/dev/null; wait $K 2>/dev/null; kill $X $W 2>/dev/null; wait $X $W 2>/dev/null; head -c 300 "$T/log"; rm -rf "$T"

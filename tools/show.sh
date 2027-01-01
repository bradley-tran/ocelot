#!/bin/bash
# show.sh <address or file> [--js] [columns]: prints a page with empty folders for its data. BIN is the program to use.
# LISTS is a folder with the lists of ads, such as ~/.cache/ocelot/lists.
H=$(mktemp -d /tmp/survey-XXXX); u=$1; [ -f "$u" ] && u=file://$(realpath "$u"); mkdir -p "$H/cache/ocelot"; [ -n "$LISTS" ] && cp -r "$LISTS" "$H/cache/ocelot/lists"
env -i PATH=/usr/bin LANG=C.UTF-8 HOME="$H" XDG_DATA_HOME="$H/d" XDG_CACHE_HOME="$H/cache" XDG_CONFIG_HOME="$H/f" XDG_RUNTIME_DIR="$H" "${BIN:-$(dirname "$0")/../target/release/ocelot}" --dump --stats --cols "${3:-160}" $2 "$u"; rm -rf "$H"

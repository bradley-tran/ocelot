#!/bin/bash
# engine.sh: finds out which parts of QuickJS the scripts of pages need most, so that Clang can make these faster, and
# writes that to vendor/rquickjs-sys/quickjs.profdata. Only needed after QuickJS has changed a lot.
# engine.sh compare: shows how long the same work takes with GCC, and with Clang and the profile.
# The profile knows functions by the path of their file, so all of this runs where the build does.
cd "$(dirname "$0")/../vendor/rquickjs-sys" || exit 1
TOOLS=../../tools/engine
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
FLAGS="-O3 -D_GNU_SOURCE -Iquickjs -ffunction-sections -fPIC -w -lm"
SOURCES="$TOOLS/drive.c quickjs/quickjs.c quickjs/libregexp.c quickjs/libunicode.c quickjs/dtoa.c"

# What some sites send to browsers. It is only read, and never runs.
for site in https://react.dev/learn https://github.com/ https://discourse.org/; do
  origin=$(cut -d/ -f1-3 <<<"$site")
  curl -sL -m 20 "$site" | grep -oE '<script[^>]+src="[^"]+"' | grep -oE 'src="[^"]+"' | cut -d'"' -f2 |
    sed "s#^/\([^/]\)#$origin/\1#" | grep '^https' | head -12
done | nl -n ln | xargs -P 6 -L 1 bash -c 'curl -sL -m 20 "$1" -o "'"$T"'/$0.js"'
echo "scripts to read: $(ls "$T" | wc -l), $(du -sh "$T" | cut -f1)"
READ="$T/*.js ../../src/script/web/*.js"

if [ "$1" = compare ]; then
  gcc $SOURCES $FLAGS -o "$T/gcc" &
  clang -fprofile-use=quickjs.profdata $SOURCES $FLAGS -o "$T/clang" &
  wait
  for round in 1 2 3; do
    for program in gcc clang; do echo "$program: $("$T/$program" $READ -- $TOOLS/work.js 2>/dev/null)"; done
  done
  exit
fi
clang -fprofile-generate="$T/raw" $SOURCES $FLAGS -o "$T/train" &&
  "$T/train" $READ -- $TOOLS/work.js &&
  llvm-profdata merge -o quickjs.profdata "$T"/raw/* && ls -l quickjs.profdata

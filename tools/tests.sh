#!/bin/bash
# tests.sh: builds the tests and runs all of them in parallel parts. Tells how many ran, and how many there are.
# The tests of pictures run again as if the terminal was Ghostty or Rio.
# tests.sh <filter>…: only runs those.
cd "$(dirname "$0")/.."; T=${OCELOT_TOOLS:-/tmp/ocelot-tools}; mkdir -p "$T"
# With so many units, a change is built again in seconds.
export CARGO_PROFILE_TEST_OPT_LEVEL=1 CARGO_PROFILE_DEV_OPT_LEVEL=1 RUST_BACKTRACE=0
cargo rustc --bin ocelot --profile test --message-format=json -- -C codegen-units=3000 2>"$T/build.err" >"$T/build.json"; code=$?
B=$(python3 -I - "$T/build.json" <<'P'
import json,sys
exe=''
for l in open(sys.argv[1]):
    try: m=json.loads(l)
    except ValueError: continue
    if m.get('reason')=='compiler-message' and m['message']['level'] in ('error','warning'): print(m['message']['rendered'][:3000],file=sys.stderr)
    exe=m.get('executable') or exe
print(exe)
P
)
[ $code = 0 ] || { tail -5 "$T/build.err"; exit 1; }
if [ $# != 0 ]; then exec "$B" "$@"; fi
rm -f "$T"/part*.log "$T"/like-*.log
V=viewer::refresh_tests:: D=script::tests::
"$B" tests::updates:: tests::scopes:: $V --test-threads=6 >"$T/part1.log" 2>&1 &
"$B" $D --test-threads=12 >"$T/part2.log" 2>&1 &
"$B" viewer:: --skip $V --test-threads=8 >"$T/part3.log" 2>&1 &
"$B" --skip tests::updates:: --skip tests::scopes:: --skip viewer:: --skip $D --test-threads=8 >"$T/part4.log" 2>&1 &
wait
for like in ghostty rio; do
 OCELOT_TEST_TERMINAL=$like "$B" viewer::picture_tests:: viewer::behind_tests:: viewer::film_tests:: viewer::paper_tests:: --test-threads=8 >"$T/like-$like.log" 2>&1 &
done
wait
grep -H '^test result' "$T"/part*.log "$T"/like-*.log | sed 's|.*/||'
grep -H -E '^test .*FAILED|panicked at' -A1 "$T"/part*.log "$T"/like-*.log | sed 's|.*/||'
echo "listed: $("$B" --list 2>/dev/null | grep -c ': test$')  ran: $(grep -h -oE '[0-9]+ passed; [0-9]+ failed; [0-9]+ ignored' "$T"/part*.log | awk '{s+=$1+$3+$5} END{print s}')"

#!/bin/bash
# profile.sh <program> <name> [times]: where the computing goes while clicks.py uses a site, by kinds of work and by function.
# LEAST says how many percent a function needs to be listed.
cd "$(dirname "$0")/.."; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
program=$(realpath "$1")
# Kernels often only allow this much: no call chains, and nothing of the kernel itself.
printf '#!/bin/sh\nexec perf record -q -B -e cycles:u -F 499 -m 32 -o %s/data %s "$@" 2>/dev/null\n' "$T" "$program" >"$T/run"; chmod +x "$T/run"
PYTHONDONTWRITEBYTECODE=1 tools/clicks.py -n "${3:-30}" "$T/run" -- "$2"
perf report -i "$T/data" --no-children --sort symbol --stdio --percent-limit 0 2>/dev/null | python3 -I -c '
import re, sys
KINDS = [("scripts", r"^(JS_|js_|lre_|__JS|free_|bf_|dtoa|JSString|find_|add_|resize_|async_|gc_|mark_|string_|build_|emit_|next_token|resolve_|get_)|rquickjs|ocelot::script::(engine|stage|news)"),
         ("drawing", r"ocelot::(paint|grid|picture|panes|pins|prints|gallery|colors|corners|gradient|shapes|drawing|toggles|icons|glyphs)|resvg|usvg|tiny_skia"),
         ("corrections and opening", r"ocelot::(fixes|fit|unfold|overlays|sliders|formulas|dom|raised|late|slots|states)|blitz_dom::traversal"),
         ("styles", r"style::|selectors::|cssparser|servo_arc"),
         ("layout", r"blitz_dom|taffy|parley|harfrust|skrifa|read_fonts|stylo_taffy|icu_|fontique"),
         ("memory", r"malloc|free|memcpy|memmove|memset|memcmp|realloc|calloc|_int_|unlink_chunk"),
         ("passing on", r"postcard|serde|ocelot::wire"),
         ("other parts of Ocelot", r"ocelot")]
sums, tops, least = {}, [], float(sys.argv[1])
for line in sys.stdin:
    found = re.match(r"\s*([\d.]+)%\s+\[.\]\s+(.*?)\s*$", line)
    if not found: continue
    share, name = float(found[1]), found[2]
    kind = next((kind for kind, rule in KINDS if re.search(rule, name)), "other")
    sums[kind] = sums.get(kind, 0) + share
    if share >= least: tops.append(f"  {share:5.1f}% {name[:130]}")
print(", ".join(f"{kind} {share:.0f}%" for kind, share in sorted(sums.items(), key=lambda it: -it[1])))
print("\n".join(tops))' "${LEAST:-1}"

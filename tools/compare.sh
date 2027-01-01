#!/bin/bash
# compare.sh <old> <new> <folder> <js|plain> [names…]: shows the sites with both programs, one right after the other, and
# counts the words that only one of them shows.
D=$(cd "$(dirname "$0")"; pwd); old=$1; new=$2; out=$3; j=; [ "$4" = js ] && j=--js; shift 4; mkdir -p "$out"; N=" $* "
one() { BIN=$old "$D/show.sh" "$2" "$j" 160 >"$out/$1.a" 2>"$out/$1.a.err"; BIN=$new "$D/show.sh" "$2" "$j" 160 >"$out/$1.b" 2>"$out/$1.b.err"; }
while read -r n u; do [[ $N == "  " || $N == *" $n "* ]] || continue; while [ "$(jobs -rp | wc -l)" -ge 5 ]; do wait -n; done; one "$n" "$u" & done <"$D/sites.txt"; wait
python3 -I - "$out" <<'P'
import collections,glob,os,re,sys
for f in sorted(glob.glob(sys.argv[1]+'/*.a')):
    a,b=[collections.Counter(re.findall(r'\w{2,}',open(p,errors='replace').read())) for p in (f,f[:-1]+'b')]
    lost,won=a-b,b-a; n=sum(lost.values())
    print(f"{os.path.basename(f)[:-2]:12} {sum(a.values()):6} {sum(b.values()):6}  lost {n:4}  won {sum(won.values()):4}  ",' '.join(list(lost)[:12]) if n>3 else '')
P

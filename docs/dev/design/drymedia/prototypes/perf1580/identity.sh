#!/bin/bash
# identity sweep: library field vs kernel field, several boards and dpis.
# Since #1588 the library itself takes the kernel path, so this script's "lib" arm is the
# kernel path too: to compare against the old interpreted passes use
# scripts/identity_check.sh BASE_WORKTREE --loader lib/drychalk.ps.
cd "$(git rev-parse --show-toplevel)"
OUT=${1:?usage: identity.sh OUTDIR}
PS=./target/release/pscat
K='(docs/dev/design/drymedia/prototypes/perf1580/dcfield_kernel.ps) run /strict .kernelmode'
LIBS='(lib/artkit.ps) run (lib/paintkit.ps) run (lib/drykit.ps) run (lib/handscript.ps) run (lib/strokeglyphs.ps) run (lib/drychalk.ps) run (lib/mathkit.ps) run'
GHOST='/Ghost { (old notes, x2) 120 300 << /Size 40 >> sgpath 300 250 moveto 200 250 100 0 300 arc }'
i=0
while IFS='|' read -r page dpi board; do
  i=$((i+1))
  for arm in lib kern; do
    pre=""; [ $arm = kern ] && pre="$K"
    printf '%s\n%s\n%s\n.kernelstats 3 array astore ==\nshowpage\n' "$LIBS" "$pre" "$board" > $OUT/c$i-$arm.ps
    $PS --headless --dpi $dpi --page $page --png $OUT/c$i-$arm.png $OUT/c$i-$arm.ps > $OUT/c$i-$arm.out 2>&1
  done
  if cmp -s $OUT/c$i-lib.png $OUT/c$i-kern.png; then r=IDENTICAL; else r=DIFFERENT; fi
  echo "case $i ($page @ $dpi: $board) $r kernelstats=$(grep '^\[' $OUT/c$i-kern.out)"
done <<CASES
1280x720|72|28 40 1224 652 << /Surface /greenboard /Tray 14 $GHOST >> dcboard
1280x720|144|28 40 1224 652 << /Surface /greenboard /Tray 14 $GHOST >> dcboard
720x480|72|20 20 680 440 << /Surface /slate >> dcboard
720x480|216|20 20 680 440 << /Surface /slate /Seed 9 /Haze 0.8 >> dcboard
612x792|144|40 40 532 712 << /Surface /greenboard /Seed 3 /Haze 0.2 $GHOST >> dcboard
400x300|72|0 0 400 300 << /Surface /slate /Seed 17 /Tray 10 >> dcboard
720x480|144|gsave 30 rotate 120 -120 translate 20 20 500 300 << /Surface /greenboard /Seed 5 >> dcboard grestore
CASES

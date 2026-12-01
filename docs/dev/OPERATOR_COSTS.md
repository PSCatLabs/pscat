# Operator costs: charging work against the limits

Every operator that does work in proportion to an operand's size (a scan of a
string, a copy of an array, a walk of a dictionary or of the operand stack)
charges that work against `--max-steps` before or while it does it. The
convention is a step per KiB of bytes, as a file read is counted, and a step
per 64 array or dictionary slots. Use the `Interp` helpers:

| Helper | Use it for |
|---|---|
| `charge_copy(bytes)` | a copy of a string's bytes: asks `--max-memory` first, then a step per KiB |
| `charge_scan(bytes)` | a pass over a string with no copy (`search`, `cvi`) |
| `charge_slots(n)` | a copy of `n` array elements or dictionary entries (`aload`, `array`) |
| `charge_slots_into(dst, n)` | the same copy written into `dst`, with the journal's copy of `dst`'s whole backing store inside a `save` (`copy`, `putinterval`) |
| `look_before_publish(n)` | the last look, after a large result is made and before it is pushed or written: the clock or the heap may have passed a limit while it was made |
| `poll_limits(steps)` | an operator's own loop, every few thousand items |
| `check_alloc(bytes)` | an allocation, refused before it is made |

Charge after every other refusal (a `typecheck`, an access or range error
costs nothing) and before the work, and look again before publishing the
result, so a call a limit stops leaves its operands as it found them. An
operator that changes an operand in place as it goes (`bind`) measures and
charges the whole of its work first, so a stop never leaves it half done.

## The conformance test

`tests/operator_cost_conformance.rs` checks this for every operator in
`systemdict`, found at test time. For each operator it:

1. **Discovers the operands it takes.** Tuples of up to six values from a
   small alphabet (`0 1 1.5 true (x) [1 1 10 10] {1 pop} /x <<0 0>>`) are
   grown from the top of the stack down: `stackunderflow` asks for one more
   operand, `typecheck` drops the tuple, anything else accepts it.
2. **Makes probes.** In each accepted tuple, one operand at a time is swapped
   for a large one: a 16 MiB string (`S`), a 1M-element array of numbers
   (`A`), a 1M-object procedure (`P`), a 1M-entry dictionary (`D`), a 16 MiB
   name (`N`), or the count 10^7 (`I`). A probe's key says which operand,
   counted from the top: `S@1` is a large string one below the top. A key
   like `S1+S0` swaps every composite operand at once (one storage for
   `s s copy`). `K` puts a 100000-deep operand stack under the operands,
   `Km` the same with a mark at its bottom, and `K#` also sets every integer
   operand to 99999.
3. **Measures the steps.** The probe's small and large runs are the same
   program apart from the fixture they name, so the difference in
   `steps_used` is the operator's own charge. A difference of 16 steps or
   more is `linear`. This is exact and does not depend on the machine.
4. **Measures CPU time, only for probes that are not linear.** After one
   warm-up call (so a name interned by an earlier probe changes nothing), the
   large run is timed against the small run on the thread CPU clock, best of
   three, over a loop of up to 100 calls. Uncharged work over 500 ms in the
   loop (about 5 ms a call) fails as a new gap; the classify run (below)
   proposes a gap row from 50 ms (about 0.5 ms a call). A gap pinned in the
   data file is not timed again, so a quicker machine cannot make it fail,
   and the tenfold margin keeps a probe near the classify line on one machine
   from failing on another. Off on Windows (no thread CPU clock) and in
   unoptimised builds.
5. **Checks each linear probe three more times.** A hundred caught calls
   (`{ ... } stopped`) run into a step cap four calls deep, so the charge of a
   failed call is not lost. A call stopped by a step cap halfway through its
   charge leaves the operand stack exactly as it was: every slot's type,
   attributes and contents (a digest of a string's bytes, an array's elements,
   a dictionary's entries) and which slots share storage. And for a probe
   charged a thousand steps or more, a call stopped by the clock a twentieth
   of the way in leaves it too: a result published after the clock passed is a
   `late` probe. (A stop that comes before the operator starts leaves the
   stack as well, so a slow machine makes this check less sensitive, not
   wrong.)
6. **Checks the memory cap**, in `tests/operator_cost_memory.rs` (a binary of
   its own, one test, since the cap counts the whole process's heap): every
   `linear` or `late` probe whose call grows the heap by 8 MiB or more is
   refused under a cap of half that growth, before it has taken twice the cap,
   with the operand stack as it was.

The operators are dealt into eight shards (`shard_0` ... `shard_7`), which run
on parallel threads, at most three at once (`PSCAT_COST_JOBS` changes it) so
the fixtures of many shards are not alive together; the whole file takes
15-25 s on the `ci` profile (about 40 s of CPU on one thread). In
a plain dev-profile `cargo test` the CPU signal is off and only the step
facts are checked.

## The data file

`tests/data/operator_cost_classes.txt` pins the result, one row per class per
operator, tab-separated: `op class probes note`.

| Class | Meaning |
|---|---|
| `O1` | No probe costs more steps with a large operand. |
| `linear` | The listed probes are charged for their size; the rest are O1. |
| `runs` | As `linear`, for an operator that runs a procedure (`exec`, `if`, `repeat`, `forall`): the procedure's own steps are the charge, and a cap that stops it finds the operands already taken, as PostScript says, so the operand check is skipped. |
| `exempt` | The listed probes (`*`: the whole operator) are not measured. The note says why: it ends the run, touches files, or is too slow for the harness. |
| `late (known gap)` | As `linear`, but a call stopped by the clock publishes its result: the operator makes it after its last look at the limits. Not re-checked for being fixed (the clock is not exact); remove the row once it is. |
| `memory (known gap)` | Rows naming `linear` probes the memory check skips: the call is not refused in time under the memory cap. These probes also have a `linear` or `late` row. |
| `exempt (known gap)` | The listed probes do real work that is not charged. The row keeps the test green and the gap visible. Once an issue tracks it, write `exempt (known gap #NNN)`. |

The test fails when:

- an operator has no row (a new operator), or a row names an operator or a
  probe that no longer exists;
- a probe listed `linear` or `runs` no longer costs more steps (a charge was
  removed: this is what catches a regression);
- a probe measures linear but is not listed (a new charge: list it), or a
  known gap measures linear (fixed: make it `linear`);
- an unlisted probe does over 500 ms of uncharged work, or runs into the
  harness's own 20 s cap;
- a linear probe's hundred caught calls pass a small step cap, or a call
  stopped halfway changes its operands.

## Classifying a new operator

1. Run the harness in classify mode, which prints the measured rows for
   every operator instead of checking them:

   ```sh
   PSCAT_COST_CLASSIFY=1 cargo test --profile ci --test operator_cost_conformance shard -- --nocapture 2>&1 | grep -P '^\S+\t'
   ```

   `PSCAT_COST_ONLY=name1,name2` limits a run (checking or classifying) to
   those operators and prints every probe with its two program texts.
2. Copy the operator's rows into the data file, in sorted order.
3. A `linear` row needs no note. Check it is the charge you meant.
4. An `exempt (known gap)` row is work the operator does without charging
   it. Charge it if the fix is small (see the helpers above), and rerun. If
   not, keep the row, write in the note what is not charged and how much CPU
   time a call takes, and list it in the PR body for the dispatcher to file.
5. An operator that runs a procedure gets `runs`, not `linear`.
6. An `exempt` row needs a reason a reviewer can check.

## The extreme-value sweep

`tests/operator_extreme_values.rs` runs every operator on every tuple of zero
to three operands from {0, -0.0, 1, -1, i32::MAX, i64::MAX, i64::MIN, 1e300,
-1e300, NaN, inf}, plus one or two operands mixing those with a string and two
arrays of extremes, once with no current path and once with an open one. A
panic fails, unless `tests/data/operator_panic_gaps.txt` lists it; a listed
panic that no longer happens fails too. The list is empty now (#1522, the last
row, is fixed); a program that was once on it stays as a plain test in the file.
The file takes about a second.

## A repeated key in a `<< >>` literal keeps its first value (issue #1727, 2026-12-04)

`<< /k 1 /k 2 >> /k get` gave 2 in pscat and 1 in Ghostscript 10.07.1. It now
gives 1. Found by the #1685 slice 3 work (PR #1721): a producer can repeat a key,
and the two interpreters disagreed.

## What the PLRM says

It does not leave it open. The entry for `>>` (PLRM 3rd ed., section 8.2, p. 526)
says the operator "is equivalent to the following code":

```
counttomark 2 idiv
dup dict
begin
   {def} repeat
   pop
   currentdict
end
```

`{def} repeat` pops the pairs from the top of the operand stack, so it defines
the LAST pair first and the FIRST pair last. A later `def` of a key replaces an
earlier one, so the first pair's value is the one left. First wins, which is
what Ghostscript does. (The text says nothing outright about repeated keys; the
equivalent code decides it.)

## Ghostscript 10.07.1, checked by hand

- `<< /k 1 /k 2 >> /k get` is 1; three repeats give 1 and `length` 1.
- 500 pairs over 50 names, and 30 integer pairs over 7 keys: the first value
  of each key, whatever the number of pairs.
- Keys that compare equal are repeats: `<< 1 /int 1.0 /real >>` and the same in
  the other order, `<< /n /name (n) /str >>` and the other order. The first
  pair wins in every case and `length` is 1.
- `mark /k 1 /k 2 >>` and a literal nested in a literal follow the same rule.
- `put` and `def` still replace: `2 dict dup /k 1 put dup /k 2 put /k get` is 2
  and `<< /k 1 /x 5 >> dup /k 7 put /k get` is 7.

## The change

Only `>>` (`dict_from_mark`, `src/ops/dict.rs`): a pair whose key is already
`known` in the dictionary being built is dropped. `put`, `def` and the dict-valued
operators that call `put_obj` are untouched. `tests/dict_literal_duplicates.rs`
pins each case above and runs the same program through a real `gs` when one is
installed.

## Does anything rely on last-wins?

Library and gallery code does not. A temporary build that logged every dropped
pair ran the `%%SelfTest` blocks of every library in `selftest/libraries.txt`,
the strict-lint drivers in `selftest/drivers/`, and every file in `examples/`
and `gallery/`: no repeated key in any of them. A static search of `lib/`,
`examples/`, `gallery/` and the docs for a literal with a repeated key found only
operand names (`/Text appiece /Text get`), not keys. The two-binary identity
check (`scripts/identity_check.sh`, base and head binaries, a control that
differs) over all 175 tracked files in `examples/`, `gallery/` and
`selftest/drivers/` gave 214 of 214 pages identical (4 files fail the same way in
both trees and were skipped), so no render changes.

The tests did. A build that logged every dropped pair with a different value ran
the whole suite: eight test files built an options dict as `<< BASE EXTRA >>`
(or `<< /Width 3 {opts} >>`) and counted on EXTRA overriding BASE. Twelve of
those tests failed, and six more passed only because the override was now
silently ignored, so they no longer tested what they said. Each now puts the
override FIRST: `<< EXTRA BASE >>`. The logged run after the change shows every
remaining dropped pair is a default that an override meant to beat.
(`drychalk`, `drycharcoal`, `drycrayon`, `drykit`, `fillkit`, `hatchkit`,
`paintkit`, `typewrite`.) Anyone who builds an options dict the same way by
appending an override must now put it first, which is also what makes the
program mean the same under Ghostscript.

## The key object

When a repeat is `1` and `1.0` (the same key), gs keeps the first value under the
LAST repeat's key object: `<< 1 /int 1.0 /real >> { pop == } forall` prints `1.0`
and the reverse order prints `1`. pscat does the same (the value of the first pair
is stored again under the last repeat's key). A real key is otherwise kept as a
real in both (`<< 1.0 /real >>` reads back `1.0`).

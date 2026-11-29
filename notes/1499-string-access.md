## noaccess and readonly strings, cvs/cvrs operand order, charged string copies (issue #1499, 2026-11-28)

Follow-up to #1362 (`notes/1362-noaccess-string-operators.md`, Codex nitpicks on PR #1490). Every item
was probed against gs 10.07.1 (`gs -q -dNODISPLAY -dNOSAFER -dBATCH -dNOPAUSE -c`) and is pinned in
`tests/string_access.rs`, which runs gs too when it is installed (223 programs; the expected output of
each is gs's). `tests/string_limits.rs` is the limits half (one test, tracking allocator).

### What gs does, and what pscat now does

| program | gs | pscat before |
|---|---|---|
| `(7) noaccess cvi`, `cvr`, `cvn` (also `(ab) noaccess cvi`, `() noaccess cvn`) | `invalidaccess`, operand left; before any syntax error | converted it |
| `7 (xx) readonly cvs`, `12345 5 string readonly cvs`, `... executeonly cvs` | `invalidaccess` (before `rangecheck`) | wrote into it |
| `255 16 (xx) readonly cvrs`, `(abc) readonly 0 65 put`, `0 (x) putinterval`, `(a) (abc) readonly copy`, `readstring`/`readline`/`readhexstring` into one | `invalidaccess`, before every other check of the call | wrote into it |
| `(a) readonly wcheck`, `(a) noaccess wcheck`, `(a) noaccess rcheck` (also a `noaccess` file) | `false` | `true` |
| `(abc) noaccess 0 get`, `5 get`, `(x) get`, `0 1 getinterval`, `-1 1 getinterval` | `invalidaccess`, before the index or length is looked at | read it |
| `(abc) noaccess 0 65 put`, `0 (x) putinterval`, `0 (x) noaccess putinterval` | `invalidaccess` | wrote or read it |
| `1 cvs`, `16 cvrs` | `stackunderflow` | `typecheck` |
| `255 40 1 cvrs`, `255 16 cvrs` (stack `255 16`: buffer 16, radix 255) | `rangecheck`: the radix is checked before the buffer's type | `typecheck` |
| `(a) 16 (xx) cvrs` | `rangecheck`: a number that is not a number is a range error here, but after the buffer's access (`(a) 16 (xx) readonly cvrs` is `invalidaccess`) | `typecheck` |

A string now takes the write half of access as an array does since #1189: `Object::readonly` is set by
`readonly` and `executeonly` on a string too (`Object::is_readonly`, `check_writable`). `noaccess` sets
the string's own flag instead, not `readonly` (`is_readonly` is false for it): it is unwritable
(`is_unwritable`, which `check_writable` and `wcheck` ask) and unreadable (`check_readable`). The views made from a `readonly`
string by `getinterval` (already), `search`, `anchorsearch` and `token` carry the flag (`wcheck` of each is
false in gs), through `view_of`. `readstring`, `readline` and `readhexstring` check their string before
the file (`pop_writable_string`).

Order, as gs does it: `cvs`: both operands, then the buffer is a string, writable, and `any` readable,
then the length. `cvrs`: buffer and radix popped, radix an integer then 2..=36, buffer a string, writable,
then the number (`stackunderflow`, and `rangecheck` for a non-number). `get`, `getinterval`, `put` and
`putinterval` look at the container's access before the index, value and length (a peek at the operands
for `getinterval` and `putinterval`, so a refused call has popped nothing). `search`, `anchorsearch` and
`token` were already in gs's order (#1362).

### Limits (the recurring review defect)

Every copy of a string's bytes is asked of `--max-memory` and counted as work (a step per KiB, as a file
read is) before it is made, through `Interp::charge_copy`, and only after every refusal, so a refused call
costs nothing: `token` (the scanner owns its bytes, so the whole string is copied per token; this was the
last item of the issue), `putinterval` and `copy` of a string (the copy made for overlapping views) and
`cvs` (moved onto the helper). `cvi` and `cvr` read the string in place now (no `text()` copy, which also
cost up to three times the string for bytes above 127, and no copy of it into the "not a number" message,
which is cut at 40 bytes) and count the pass (`charge_scan`). `cvn` makes the text of its string (bytes that are not UTF-8 become 3-byte U+FFFD) and interns a
copy: it sizes the repaired text without making it (`lossy_len`), asks the memory cap for the text and the
copy together (twice the text when it was repaired, once when it was not) and counts the string as work,
all before either is made. `cvs` of a name charges and preflights like `cvs` of a string, and a name too
long for the buffer is a free `rangecheck`. `search` and `anchorsearch` scan in place and count the pass.
`readline` and `readhexstring` take both operands before they look at the string (`(s) readonly readline`
is `stackunderflow`; `readstring` is `invalidaccess`). `tests/string_limits.rs` asserts the steps with `Interp::steps_used` (zero extra for a
short string, 16000+ more for a 16 MiB one), the memory refusal (`MemoryExceeded`, operands left), that a
refusal by access or by `rangecheck` is not charged, and that a hundred of each pass a 1000-step cap.
Each new charge and check was removed in turn and the test run: every one fails its test.

### Not done (proposed follow-ups)

- `executeonly` strings: gs refuses to read one (`(7) executeonly cvi`, `0 get`, `rcheck` is false) and
  `(abc) executeonly readonly` is `invalidaccess`; pscat treats `executeonly` as `readonly`. Real Type 1
  fonts say `executeonly` on their way in, so reads are still never refused.
- `length`, `forall`, `eq`, `=` and `print` of a `noaccess` string are `invalidaccess` in gs, and `==`
  prints `-string-`; `noaccess` arrays refuse `get`/`getinterval` too; the search/token result views do not
  carry `executable` as gs's do; a `noaccess` filename string is still accepted by `file`.
- `cvn` of a string over 1023 bytes is `limitcheck` in gs; names of 64 KiB and more are built on purpose in
  `tests/host_api.rs` and `tests/host_utf8_text_1446.rs`, so it stays allowed (a first version refused it
  and broke them).
- The kernel's own writers (`kfstore` and the `Buf` writer in `src/kernel/mod.rs`) write through
  `borrow_bytes_mut` without `check_writable`: a crafted state dict reached through `execstack` could
  hand them a read-only string. `[1] readonly 0 1 putinterval` is `typecheck` here, `invalidaccess` in gs
  (the array arm checks its source type first).
- `wcheck` of a file that is not `noaccess` (gs: false for a read file).
- `(a) cvi` is `typecheck` in gs, `syntaxerror` here. `-1 16 cvrs` is 64-bit in gs (`FFFFFFFFFFFFFFFF`),
  32-bit here; `1e20 10 cvrs` is `(1e+20)` in gs, `rangecheck` here.

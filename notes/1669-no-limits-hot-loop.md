# #1669: #1567's no-limits slowdown was in the hot loop's inlining

#1567 (PR #1665, f892bbc3) was reported to make plain runs with no limits
2.5-7% slower (min CPU, loaded machine). Confirmed by instruction count
(`/usr/bin/time -l`, "instructions retired": min of 3, interleaved, with an
identical-binary control) and fixed without changing #1567's behaviour.

## What it was

Nothing new ran per step. The memory caps grew (`LimitProbe` now carries a
`MemBudget` with the interpreter's own meter, and `Limits` has a fourth
field), and three helpers that the interpreter's hot loop inlines grew with them:

- `Interp::check_alloc` is inlined into `execute_resolved` (executable
  strings), which is `#[inline(always)]` into `execute_name` and
  `step_n_inner`. Its whole look at both caps came along, and the hot loop's
  register allocation changed with it.
- `next_item` tested `!self.limits.is_none()` (now four fields) before the
  frame kind, on every pass, to decide whether to take a show frame's probe.
- `limit_probe` (inlined for an image frame's probe in the same loop) grew
  by the memory caps.

So `step_n_inner` came out 580 bytes larger, and a plain `for`/`repeat` loop
retired 2.6-3.8% more instructions. That is the same sensitivity that #1188's
note near `charge_probed_steps` records.

## The fix

- `check_alloc` and `limit_probe` are now an inlined test (`limits_memory()`,
  `limits.is_none()`) and an out-of-line rest (`check_alloc_slow`, which is cold,
  and `limit_probe_set`).
- `next_item` tests the frame kind first, then the limits.
- `LimitProbe::is_none()` replaces `== LimitProbe::NONE` (a compare of every
  field's value) where the rasteriser, shading and decode budget branch on it. It
  is true exactly when every field is `None`, which is what `NONE` is.

Behaviour is unchanged: `tests/interp_memory_1567.rs` and the limits tests
pass, and renders are byte-identical (identity check, two binaries).

## Numbers

Instructions retired, min of 3, relative to f892bbc3^ (the commit before
#1567). The control is the f892bbc3^ binary run again. The fix was measured on
main at 8eab5a0d, which has later commits on top of f892bbc3.

| file | f892bbc3 | main 8eab5a0d | **main + fix** | control |
|---|---:|---:|---:|---:|
| `0 1 1 3000000 { add } for` | +2.61% | +3.45% | **-3.63%** | +0.03% |
| bound proc call x3M | +3.81% | +4.24% | **-2.66%** | +0.02% |
| `10 string` x1M | +1.85% | +2.15% | **-0.66%** | +0.03% |
| small fill x300k | +0.58% | +0.61% | **-0.24%** | -0.41% |
| fern.ps | +1.64% | +1.41% | **-0.07%** | -0.33% |
| first_rain.ps | +2.79% | +2.68% | **+0.17%** | +0.14% |
| fugitive_pigments.ps | +2.17% | +2.90% | **+0.23%** | -0.05% |
| out_of_register.ps | +1.48% | +2.01% | **-0.28%** | +0.03% |
| blueprint_rose.ps | +2.24% | +2.91% | **+0.21%** | +0.00% |
| flying_white_reeds.ps | +2.38% | +3.13% | **+0.42%** | +0.39% |
| four_readings.ps | +2.16% | +2.93% | **+0.21%** | -0.04% |
| ring_unrolled.ps | +2.23% | +2.95% | **-0.07%** | +0.37% |
| keepin_it_real.ps | +1.70% | +2.14% | **+0.02%** | -0.03% |
| time_traveler_memo.ps | +1.15% | +1.58% | **+0.17%** | +0.02% |
| chalkboard_lecture.ps | +1.92% | +2.59% | **+0.29%** | +0.03% |
| crayon_drawing.ps | +1.75% | +2.36% | **+0.21%** | +0.00% |
| chalkproof_poster.ps | +1.87% | +2.55% | **+0.22%** | +0.02% |

The f892bbc3 column for the four loops is from a separate interleaved run
against the same base. The gallery files and the chalk-proof poster
(`docs/dev/design/drymedia/prototypes/perf1580/chalkproof_poster.ps`) render
with `--headless` and no limits. Every "main + fix" row is within the
control's gap, about 0.4%. The fix was built on main at 8eab5a0d; the rebased
commit was measured again on main at 98a14142 (below).

Between f892bbc3 and main at 8eab5a0d, main gained another 0.3-0.9% on most
files. With the fix, main is back within noise of f892bbc3^ all the same.
Which of the two causes that extra share was not looked into.

The rebased commit, measured again against f892bbc3^ (main at 98a14142
without the fix in the middle column):

| file | main 98a14142 | **main 98a14142 + fix** |
|---|---:|---:|
| `1 pop` (startup) | -0.01% | +0.17% |
| `0 1 1 3000000 { add } for` | +3.31% | **-3.26%** |
| bound proc call x3M | +3.28% | **-2.68%** |
| fern.ps | +1.59% | **-0.12%** |
| blueprint_rose.ps | +1.94% | **+0.13%** |
| chalkproof_poster.ps | +1.76% | **+0.39%** |

With limits set (`--max-steps 100000000000 --max-memory 4000 --max-time 600`),
the fix is also faster than main: -1.9% on `10 string` x1M, -7.0% on bound
procedure calls, -1.5% on fern.ps and -1.4% on the poster.

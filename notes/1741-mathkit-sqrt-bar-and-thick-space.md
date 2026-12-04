# #1741 and #1742: mathkit's root bar and thick space did not reproduce

Two issues from psanim (PSCatLabs/psanim#280, #31) said mathkit draws no bar over a `\sqrt`
radicand (#1741) and draws a semicolon for `\;` (#1742). Neither reproduces in pscat, on
`main` (069146ce) or at psanim's pin (`dbc1f1d`, built and run). This note records what was
checked, what the cause of #1742 is, and what was added so both stay true.

## #1742, `\;`: a lone backslash in a PostScript string

`(a\;b)` in PostScript is the three characters `a;b`: the string scanner eats the backslash
before it reaches mathkit, and `;` is a character mathkit draws. `\,` and `\:` "work" in the
same situation only because a comma and a colon are less noticeable. The issue's own text
quotes `(a\;b)`, and a heredoc in this repo's agent tooling really turns `\\;` into `\;`
(`od -c` on the written file shows it; the Write tool keeps `\\;`). The psanim film does not
use `\;` at all, so the report was a hand probe through such a tool.

With the backslash doubled, as every mathkit string needs, `\;` is TeX's `\thickmuskip` and
draws nothing, in the PostScript library (`mkpath`, `mkalign`, `mkmetrics`) and in the Rust
path (`pscat chalk`, `pscat::chalk`, so `chalkboard_math` in pscat-mcp): the driver generator
doubles the backslash itself, and a single-backslash `a\;b` typed as LaTeX is correct.

Checked against TeX (widths at `/Irregular 0`, `a<space>b` against `ab`; 18 mu = 1 em):

| input | mu | TeX | width added at size 100 |
|---|---|---|---|
| `\,` | 3 | `\thinmuskip` | 16.67 |
| `\:` | 4 | `\medmuskip` (natural size) | 22.22 |
| `\;` | 5 | `\thickmuskip` (natural size) | 27.78 |
| `\!` | -3 | negative thin space | -16.67 |
| `\ ` and `~` | 6 | interword space (1/3 em) | 33.33 |
| `\quad` | 18 | 1 em | 100 |
| `\qquad` | 36 | 2 em | 200 |

In script style the same commands scale with the style (`a^{x\;y}` adds 5 mu of 0.7 em).
Space is glue: it never turns a neighbouring `+` into an ordinary atom. All of these match TeX
(the stretch and shrink of `\:` and `\;` do not apply, since mathkit sets a line at natural
width, as TeX does outside a justified paragraph). Nothing needed changing.

A lone backslash before `;` cannot be told from a real `;`, so it cannot be an error like
`\sqrt` is (`mk-bare-word-needs-a-backslash`); the header of `lib/mathkit.ps` now says so.

## #1741, `\sqrt`: the bar is there

The radical's own stroke runs on from the hook's apex as the vinculum (`sgS`, the span, in
`lib/strokeglyphs.ps`'s `/radical` builder, with `mknsqrt` setting its length), over the
radicand, to just past its right edge. Read off the path at `/Irregular 0 /Jitter 0 /Slope 0`,
size 100, display style:

| formula | bar | radicand ink | bar clears the radicand by |
|---|---|---|---|
| `\sqrt{x}` | x 39.9 to 111.9 at y 72 | x 55.9 to 93.9, top 49.2 | 22.8 |
| `\sqrt{ab+c}` | x 42.9 to 305.3 at y 92 | x 58.2 to 289.3, top 75 | 17 |
| `\sqrt[3]{x}` | x 45.9 to 117.9 at y 72 | x 61.9 to 99.9, top 49.2 | 22.8 |

TeX's rule 11 puts the bar's lower edge `psi` above the radicand: 0.1475 em in display style
(`theta + |x-height|/4`), 0.05 em in text style, plus half a rule thickness for the centre-line
of a stroked bar: about 0.1675 and 0.07 em. mathkit's clearance is 0.17 em in display and 0.12
em in text (`phi` in `mknsqrt`), so it clears at least TeX's, and the rule thickness is the pen's
(mathkit draws centre-lines; the stroke width is the caller's). It was left as it is: nothing
needed correcting, and changing it would move every root on every board.

The psanim film's poster (PSCatLabs/psanim, `docs/img/gallery/quadratic-formula.jpg` at
`4c42e8d`) does show only a short stub of bar at the hook, with the `\overline` bar running
full length below it. pscat at `dbc1f1d` draws, for the film's own string
`\\frac{-b\\pm\\sqrt{\\overline{b^2-4ac}}}{2a}` with the film's options (`/Irregular 0 /Jitter 0
/Seed 1 /MathHand false`, stroked 1 round cap, 1 round join), a full-length bar from the apex plus
the `\overline` bar just below it: two bars. So the stub is not what mathkit emits. The path from
`mkpath` is identical at `dbc1f1d` and at `main` (`lib/mathkit.ps` and `lib/strokeglyphs.ps` did
not change between them). psanim's `.rundraw` (`pktype.ps`) calls `mkpath`, sets the line width and
strokes, which is what the probes did, so the cause is somewhere after the path leaves pscat in
psanim's pipeline (a reveal, a clip, a rasteriser), and that needs a frame from psanim to find.

## What was added

- `%%SelfTest` blocks in `lib/mathkit.ps`: `the-radical-draws-its-bar-over-the-radicand` (reads
  the bar off the path for `\sqrt{}` and `\sqrt[n]{}`, display and text style: it starts at the
  hook, spans and outruns the radicand, and clears it by TeX's psi) and
  `the-math-spaces-are-tex-mu` (the table above, plus "draws nothing": the same path elements as
  `ab`, and script style).
- `tests/chalk.rs`: the same two checks through `pscat::chalk`'s driver, with single-backslash
  LaTeX as a user types it.
- Mutation checks: removing `59` from `mkctlspace` fails the spacing tests; setting the radical's
  span to 0 fails the bar tests (both in the library blocks and in `tests/chalk.rs`).
- The header of `lib/mathkit.ps` documents the mu values and the lone-backslash trap.
- Images in `1741-mathkit-sqrt-bar-and-thick-space/` (current `main`, which is also the base; the
  head renders identically): `sqrt.png`, `sqrt-index.png`, `spaces.png`, `quadratic.png` are
  `pscat chalk` boards; `trap.ps` / `trap.png` show the lone-backslash string against the doubled one.

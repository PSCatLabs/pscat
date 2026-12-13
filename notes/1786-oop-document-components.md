## Object-oriented PostScript, phase 3c: document components over pagekit (issue #1786, 2026-12-13)

`examples/oop_invoice.ps` is the invoice sketch of phase 1 (`examples/oop/invoice.ps`,
left in place until #1788) grown into a page someone could send: a US Letter
invoice from a fictional letterpress studio to a fictional bookshop, built
from classes on `lib/oop.ps`, with `tests/oop_invoice.rs` beside it. Nothing
in `lib/` changed. Every name, address, phone number (555-01xx) and mail
domain (`.example`) in it is made up.

### What it is

- `Component` carries the theme (a pagekit palette in a field, the column
  positions as class constants, `/shade /face /at /atr` helpers). Every other
  class inherits it, so the whole document is recoloured by one edit to its default (each object holds its own `/palette`, so
  giving one object another palette changes only that object's marks).
- `Letterhead` and its subclass `PressHead` (logo block, heavy rule over a
  hairline; overrides `/logo /rules /nameX` only), `Party` (the billed-to
  block), `Line` with `Hours` (a unit on the quantity and the rate), `Sum`
  with `Discount` (a share of a base) and `GrandTotal` (the boxed row), and
  `Invoice`.
- The invoice never asks what a line is: it sends `/row`, `/height` and
  `/amount` to each, through `oop-sender` with `fp-map` and `fp-fold` for the
  totals (design doc 7.7). A discount is handed its base with `/with`, so
  the discount class never reaches into the invoice.
- Over pagekit: the `/vellum` palette, `pgzfitmax` on the company name, the
  customer name and each description, `pgframe` for the balance due, and
  artkit's `tfblock` (which pagekit builds on) for the payment terms.
  `lib/pagekit.ps` is read and not changed.
- Money is whole cents. A line rounds `qty * price` once; a discount rounds
  its share as a positive number and negates it; tax is rounded once. The
  printed rows therefore add up exactly. `tests/oop_invoice.rs` works the
  totals out again in integer arithmetic, checks the rows' identities
  (subtotal + discount + tax = total; total + deposit = balance due),
  and swaps three letterheads (the base class, the example's `PressHead`, and
  a subclass written in the test) into one invoice with `/with`: the pixel
  rows below the header are identical, the header differs, the totals are
  equal. Mutation checks run by hand, all caught: a changed price; the
  letterhead's rule moved into the body; tax rounded down; a discount
  rounded after negation (the tie test).

### Finding: library procedures and the object's own fields

artkit and pagekit procedures keep their working state in globals written
with `def` (`/tkx exch def`, `/pggdict exch def`, ...). In a method the top
dictionary is the instance, and the object system refuses an undeclared name
defined there (design 7.2, step 6). So a method cannot call `showctr`,
`tfblock`, `pgzfitmax` or `pgframe` directly. The idiom used here is one
helper in the example, `/scratch { 24 dict begin exec end } def`, and a
method whose body is `{ ... } scratch`: the body runs under a dictionary of
its own, where `def` is harmless, with the receiver's fields still readable
below it. Two rules follow, both in the example's header: inside a
`scratch` body change a field with `store`, never `def`; and a local
(`/y`, `/o`, `/i`) shadows a field of the same name, so the fields of these
classes are not named like any of them. This is the hazard 7.8 describes
("a method's fields are in scope for everything it calls"), met from the
other side; it is not a library defect and `lib/oop.ps` is unchanged. A
convenience for it (a `oop-` word that runs a body under a scratch
dictionary) could be added in the guide's slice (#1783) if it recurs.

### Deviations from the issue and the sketch

| What | Why |
|---|---|
| One page, not the sketch's side-by-side pair | "Look like a document someone would send." The pair is covered by the test, which swaps letterheads, and by the second render in the review log. |
| The totals block and the lines are two small hierarchies (`Line`, `Sum`) | A discount shows in the totals block, under the subtotal it is a share of; making it a `Sum` keeps that row's code in one class. |
| Amounts in cents, as integers | See above; the sketch's unrounded reals could make the printed total differ from the printed rows by a cent. |
| Not in the gallery | The gallery manifest is owned by another change this wave; the example is a candidate for a `specimens` entry in the "Objects" group (it renders with `-dNOSAFER`-style file reads, so `playground` stays false). |
| No Ghostscript test | The example was run on Ghostscript 10.07 by hand and draws the same page; the object system's own parity is tested in `tests/oop.rs`. |

### Rounding

`round` is half up, so a tie on a negative number goes toward zero's other side. The discount is
rounded as a positive number and negated (tested); a charge with a negative quantity or price (a credit
line) is not given the same treatment, and tax is rounded once on a net that is positive here. The rates
are reals, exact at a tie only when binary-exact (8.25 is); a real invoicing library would carry rates in
basis points.

### Not done

- `pgletter` (a cover letter as a second page) and a multi-page invoice (the
  line list does not paginate; five lines and a discount fit with room).
- Retiring `examples/oop/invoice.ps` (#1788) and the site page's pointer to it.

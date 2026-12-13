## oop 3c: document components over pagekit (PR #1799, issue #1786, 2026-12-13)

- **What changed / what to look at:** a new example, `examples/oop_invoice.ps`: a US Letter invoice built from classes (letterhead, lines, totals) over `lib/pagekit.ps`. The second image is the same invoice with the plain `Letterhead` swapped in for `PressHead`; only the header differs. New files, so there is no "before".
- **Perceptual check:** the issue has none; the reviewer judged against its stated intent (a document someone would actually send, with a letterhead, invoice lines and totals) and `TASTE.md`.
- **Reviewer:** PASS, round 1 (https://github.com/PSCatLabs/pscat/pull/1799#issuecomment-7671124890). Two polish notes: the plain letterhead's rule is fainter than the branded one, and the Balance due box is slightly wider than the totals rows above it.

| invoice (PressHead letterhead) | same invoice, plain Letterhead |
|---|---|
| ![after](https://github.com/PSCatLabs/pscat/blob/e01e6dee30b998b6026f90b31ff6dbf668e94428/docs/dev/review-log/pending/1786-oop-document-components/invoice-after.png?raw=true) | ![after](https://github.com/PSCatLabs/pscat/blob/e01e6dee30b998b6026f90b31ff6dbf668e94428/docs/dev/review-log/pending/1786-oop-document-components/invoice-plain-letterhead-after.png?raw=true) |

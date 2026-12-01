# Contributors

Everyone from outside the maintainers who has had a pull request merged into
pscat, with what they contributed. Entries are ordered by first merge. A maintainer adds a person
when their first PR merges, and no later than the next release (the release
checklist in [`docs/dev/RELEASING.md`](docs/dev/RELEASING.md) has the step).
Each release's [`CHANGELOG.md`](CHANGELOG.md) entry also carries a "Thanks to"
line for the contributors in that release.

People are credited for the work, however it was made. AI-assisted
contributions count the same: the contributor spent the tokens and stands
behind the change. To contribute, start with
[`CONTRIBUTING.md`](CONTRIBUTING.md).

pscat's day-to-day development is by the maintainers and the coding agents they
direct. This page lists contributors from outside that group.

## Evadne Wu

[github.com/evadne](https://github.com/evadne)

- **PDF page resources.** A page that only draws paths now gets an empty
  resources dictionary in PDF output, so strict readers accept the file
  ([#1534](https://github.com/PSCatLabs/pscat/pull/1534), closing
  [#1533](https://github.com/PSCatLabs/pscat/issues/1533)).
- **Embedded TrueType (Type 42) fonts.** Text drawn with a Type 42 font a
  document embeds now renders in the native and WebAssembly builds
  ([#1540](https://github.com/PSCatLabs/pscat/pull/1540), closing
  [#1537](https://github.com/PSCatLabs/pscat/issues/1537)).

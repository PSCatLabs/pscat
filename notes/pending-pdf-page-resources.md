## Empty resource dictionaries on PDF pages (issue number pending, 2026-11-29)

The PDF writer emits an explicit empty resources dictionary on a page drawn entirely with paths. The page tree supplies no inherited resources. This lets a validator read the page without repairing it and preserves the painted artwork.

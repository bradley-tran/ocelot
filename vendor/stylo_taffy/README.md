# stylo_taffy, changed for Ocelot

This is version 0.3.0-beta.8 of `stylo_taffy`, the part of
[Blitz](https://github.com/DioxusLabs/blitz) that hands the lengths in the styles of a page to the
layout. It can be used under the terms of [LICENSE-MIT](LICENSE-MIT) or
[LICENSE-APACHE](LICENSE-APACHE), like the original.

What is different from the original:

- `src/rows.rs` is new. It rounds vertical margins, padding, borders, gaps and heights to whole rows
  of a terminal, and lets the cells of tables grow with their text.
- `src/wrapper.rs` and `src/convert.rs` use it wherever they give such a length to the layout.
- `convert::dimension` rounds too, because Blitz reads the heights of table rows with it.
  `convert::exact_dimension` is what it was before.
- `convert::length_percentage` rounds lengths to 1/64 of a pixel, so that sums of them are exact.
  Without this, a box made exactly wide enough for a word can be a tiny bit too narrow and break it.
- `stretches_as_root` in `src/wrapper.rs` makes pages with `display: flex` or `display: grid` as wide as
  the window. In the original, their text could go on far to the right of it.

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`. Another version of Blitz needs
a new copy with the same changes. The tests with `even_gaps` in their name,
`boxes_made_for_a_word_do_not_break_it` and `pages_are_as_wide_as_the_window` fail without them.

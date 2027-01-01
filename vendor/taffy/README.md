# taffy, changed for Ocelot

This is version 0.17.0 of [Taffy](https://github.com/DioxusLabs/taffy), the library that Blitz uses to
place boxes. It can be used under the terms of [LICENSE](LICENSE), like the original. Its examples are
not in here.

What is different from the original:

- `src/compute/block.rs` finds out whether a floating box right before a box with `clear` is a reason to
  move it, before it lays out that box. The original did so afterwards, when it also found the floating
  boxes inside, and then put the box at the end of an older floating box, on top of the text there.
- `determine_content_based_container_width` in the same file lets a picture with a width of its own be narrower if it
  also has a percentage as its limit (`<img width=800>` with `max-width: 100%`). In the original, a box around such a
  picture could not shrink, and pushed what was beside it out of the page.
- `CoreStyle::stretches_as_root` in `src/style/mod.rs` is new. It lets the styles say whether the box for
  the whole page is as wide as the window. `src/compute/mod.rs` uses it instead of `is_block`.
- `Measured` in `src/tree/cache.rs` keeps the baselines of a measured box with its size. In the original, what
  is around a box could get another height when the size of the box came from the cache.
- `Contain::FORMATTING` in `src/style/mod.rs` is new. It is for boxes that keep the floating boxes and the margins
  in them inside, and are like any other box otherwise. CSS asks for that where styles depend on the size of a box.
- In `src/compute/flexbox.rs` and `src/compute/grid/mod.rs`, a box with an `aspect-ratio` gets its height from its width
  if only that is known, as a box in `block.rs` does. It is taller if its content needs that. In the original, such a
  box was only as tall as its content, so areas for pictures collapsed.
- `src/compute/grid/subgrid.rs` is new. A grid can use the columns and the rows of the grid around it (`subgrid`), with
  the names of the lines there. The original has no subgrids. `LayoutGridContainer` asks for what the styles say about
  that, and keeps the tracks that such a grid gets.
- `Style::item_is_cell` is new, for the cells of tables. Such a grid item always fills its columns, and its maximum width
  only matters for how wide these are. `src/compute/grid/alignment.rs` leaves that width out.

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`. It is no longer needed once Taffy
does this itself. The tests `boxes_below_floats_do_not_cover_text`, `pages_are_as_wide_as_the_window`,
`updated_layouts_look_like_new_ones`, `containers_keep_floats_and_margins_inside`, `boxes_keep_their_proportions`,
`pictures_shrink_with_their_box`, `cells_fill_their_columns` and those in `src/script/tests/subgrids.rs` fail without
it.

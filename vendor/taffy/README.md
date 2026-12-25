# taffy, changed for Ocelot

This is version 0.17.0 of [Taffy](https://github.com/DioxusLabs/taffy), the library that Blitz uses to
place boxes. It can be used under the terms of [LICENSE](LICENSE), like the original. Its examples are
not in here.

What is different from the original:

- `src/compute/block.rs` finds out whether a floating box right before a box with `clear` is a reason to
  move it, before it lays out that box. The original did so afterwards, when it also found the floating
  boxes inside, and then put the box at the end of an older floating box, on top of the text there.
- `CoreStyle::stretches_as_root` in `src/style/mod.rs` is new. It lets the styles say whether the box for
  the whole page is as wide as the window. `src/compute/mod.rs` uses it instead of `is_block`.

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`. It is no longer needed once Taffy
does this itself. The tests `boxes_below_floats_do_not_cover_text` and
`pages_are_as_wide_as_the_window` fail without it.

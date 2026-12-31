# stylo, changed for Ocelot

This is version 0.26.0 of [Stylo](https://github.com/servo/stylo), the part of Firefox and Servo that reads
stylesheets and works out the styles of a page. It can be used under the terms of the Mozilla Public License
2.0, see [LICENSE](LICENSE), like the original. The parts that only Firefox uses are not in here: `gecko`,
`gecko_bindings`, `gecko_string_cache` and `build_gecko.rs`.

What is different from the original:

- Styles can depend on the size of the box that something is in (container queries). Stylo can work them out,
  but the original only reads them when it is built for Firefox. Here, the setting
  `layout.css.container-queries.enabled` turns them on, like the other parts of CSS that Servo does not have yet:
  - `stylesheets/rule_parser.rs` reads `@container`.
  - `values/specified/length.rs` reads the units `cqw`, `cqh`, `cqi`, `cqb`, `cqmin` and `cqmax`.
  - `properties/shorthands.toml` and `properties/shorthands.rs` have the property `container`, which sets the name
    and the type of a container at once.
- Rules for parts of a page that only other browsers have, such as `::-webkit-scrollbar`, are read like there, and
  then nothing matches them. The original drops the whole rule, also for the other selectors in its list, and
  scripts that add one get an error. `servo/unshown.rs` knows the names, and `servo/selector_parser.rs` uses them.
  It also reads some old names of what Stylo has, such as `:-webkit-autofill`, and lets `:hover` follow
  `::file-selector-button` and `::before` follow `::slotted()`. `CSS.supports()` and `@supports` still say no to
  everything that has no effect.
- `:dir()`, `:paused` and `:muted` are new in `servo/selector_parser.rs`. Blitz finds out what they match.
- `:lang()` takes several languages, see `servo/selector_parser.rs`. The original drops such rules. It also found
  `zh-XX` in `zh-Hant-TW`, and `*` in texts without a language. Both are corrected in `extended_filtering`.
- `get_lang` in `invalidation/element/element_wrapper.rs` finds the language that the elements around had before a
  script changed it. The original looks at the wrong element, so that styles do not change.
- `stylesheets/rule_parser.rs` also reads `@page`, `@counter-style` and `@position-try`. Only the second one
  has an effect, in Blitz.
- `mask-composite` also has the names that only `-webkit-mask-composite` has in other browsers, such as `xor`. They are
  in `values/specified/svg.rs`.
- `content` can also have a text that says what it means, such as `'•' / 'point'`. The original drops the whole rule.
  This is in `values/specified/counters.rs`.
- `set_scope_root` in `stylesheets/stylesheet.rs` says which element a stylesheet is in. A `@scope` without a
  selector is about that element. In the original, it is about the whole page.
- An important `font-size` in a stylesheet of the browser says how large texts are shown, whatever a page says and also
  where the page uses `zoom`. The size that the page wants still counts for the sizes of the elements inside, and texts
  that it makes smaller than 2 pixels get no size. If the browser asks for 32 pixels, only texts that the page makes at
  least 28 pixels large get them, and all others get 16. In the original, all elements inside would only know the size from
  the browser. `apply_font_size` and `show_font_size_if_needed` in `properties/cascade.rs` find out both sizes. All
  other lengths go by the one that is shown, see `resolve` of `FontBaseSize` in `values/specified/length.rs`, and so do
  the answers for scripts in `values/computed/font.rs`, line heights in `device/servo.rs`, and `rule_cache.rs`.
- `is_dark_color_scheme` in `device/servo.rs` says no for a page without a `color-scheme`, as other browsers do. In the
  original, the texts and fields of such a page are made for a dark background if the user wants that, but the page itself
  has a light one. This function and `system_color` are also public here, so that Ocelot knows what is behind a page.

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`. It is no longer needed once Stylo reads
these for Servo too. Another version of Blitz can need another version of Stylo, and then a new copy with the same
changes. Without it, most of the tests in `src/tests/containers.rs`, `src/script/tests/containers.rs`,
`src/tests/selectors.rs`, `src/script/tests/selectors.rs`, `src/tests/sizes.rs` and `src/script/tests/sizes.rs` fail,
and also `styles_can_say_what_their_texts_mean`, `texts_have_a_language` and `languages_can_change`.

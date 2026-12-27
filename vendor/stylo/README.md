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

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`. It is no longer needed once Stylo reads
these for Servo too. Another version of Blitz can need another version of Stylo, and then a new copy with the same
changes. Most of the tests in `src/tests/containers.rs` and `src/script/tests/containers.rs` fail without it.

# rquickjs-sys, changed for Ocelot

This is version 0.15.0 of [rquickjs-sys](https://github.com/DelSkayn/rquickjs), which hands the functions of the script
engine [QuickJS](https://github.com/quickjs-ng/quickjs) to Rust. Both can be used under the terms of the MIT license,
which is in [quickjs/LICENSE](quickjs/LICENSE) for QuickJS. The tests and programs of QuickJS, and what is only for
Windows and WebAssembly, are not in here.

What is different from the original:

- `build.rs` is new. It builds QuickJS with Clang and a profile, `quickjs.profdata`, which says how often pages use each
  part. Scripts run about a quarter faster like that than with GCC. Without Clang, or with one that is too old for the
  profile, QuickJS is built as before, and Cargo says so. `OCELOT_PLAIN_ENGINE=1` does the same, and so does `CC`.
- `first_closure_var` in `quickjs/quickjs.c` is new. For each global name and import in a function, the original went
  through all of those in the whole script. Large bundles have thousands of them.
- `can_start_params` in the same file is new. At each parenthesis, the original read on to its end to find out whether an
  arrow function starts there, and then read all of it again. Now it stops at the first word that says no.
- The garbage collector only runs again when twice as much memory is in use as after its last run, or half more if that
  was over 128 MB. In the original, it is always half more.

None of this changes the bytecode of a script.

`../../tools/engine.sh` makes the profile, with the scripts of three sites and the work in `../../tools/engine/work.js`.
`../../tools/engine.sh compare` shows what it is good for. A profile of an older QuickJS or Clang does no harm, but helps
less, so make a new one after an update.

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`.

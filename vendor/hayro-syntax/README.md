# hayro-syntax, changed for Ocelot

This is version 0.10.0 of [hayro-syntax](https://github.com/LaurenzV/hayro), the library that reads the objects in PDFs for
hayro. It can be used under the terms of [LICENSE-APACHE](LICENSE-APACHE) or [LICENSE-MIT](LICENSE-MIT), like the original.
Its examples are not in here.

What is different from the original:

- `XRef` in `src/xref.rs` also tells what one has to know to add something to a file: its trailer (`trailer`), where all
  objects are (`places`), and whether these had to be searched for (`is_repaired`). The original only reads files, and
  keeps all of this to itself.
- `XRef::encryption` tells how new objects have to be encrypted, and with which key, which `src/crypto/mod.rs` knows
  from reading the file. It also says whether somebody has used the password of the owner. `rc4` is the same old method that
  the original can only use to read. What needs AES is done by Ocelot with a library that it has anyway.

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`. It is no longer needed once hayro can tell this
itself. Without it, Ocelot does not compile, because `src/pdf/changes.rs` needs it to fill in forms.

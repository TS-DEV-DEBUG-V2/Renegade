# Changes for Renegade

This is [rusty_h265](https://github.com/Remade-With-Rust/rusty_h265) 1.0.0, under its own license (Apache-2.0, next to this
file), without its examples and tests. A console does not give the part of a slice header that lists references, but the
list itself:

- `src/given.rs` is new: the program can give that list, and finish a picture without waiting for the next one
- `src/slice.rs` uses such a list instead of reading it
- `src/decoder.rs` hands it over

# Changes for Renegade

This is [rusty_vp9](https://github.com/Remade-With-Rust/remade_ffmpeg_rs) 0.4.0, under its own license (Apache-2.0, next to
this file), without its examples and tests. A console gives the values of both headers and all probabilities, and only the
tiles of a frame:

- `src/given.rs` is new: it decodes a frame from these, and has the opposite for tests
- `src/lib.rs` and `src/decode.rs` let it use the parts of the decoder

# Changes for Renegade

This is [wgpu-hal](https://github.com/gfx-rs/wgpu) 24.0.4, under its own licenses (MIT or Apache-2.0, next to this file), without
its examples. Mostly the DirectX 12 part is changed:

- `src/dx12/kept.rs` is new: the program can keep compiled shaders, so that they are not compiled again at each start
- `src/dx12/device.rs` and `src/dx12/mod.rs` ask it before they start a compiler
- `src/ready.rs` is new: it tells the program the finished code of shaders, which `src/vulkan/device.rs` and
  `src/dx12/device.rs` give to it. DirectX 12 takes this code back where Vulkan takes SPIR-V, so `src/dx12/adapter.rs` says
  that it can do that

`src/lib.rs` turns off two warnings of newer compilers.

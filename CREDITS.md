# Credits

**TS (pls @) / NotTS** (me! the creator of this wonderful project)

## Studied for this project

- **SwitchRecomp by MZ Labs** - <https://github.com/Dekopon-dev/SwitchRECOMP-Tool/>, AGPL-3.0 with additional
  terms. Its runtime is a study reference for how Horizon OS and the Maxwell GPU behave. Renegade is a separate
  implementation in Rust and does not contain its code.
- **Switchbrew** - <https://switchbrew.org>. Documentation of Horizon OS, its services and file formats.
- **NVIDIA open-gpu-doc** - <https://github.com/NVIDIA/open-gpu-doc>. Classes and registers of the GPU.
- **Mesa** - <https://mesa3d.org>. Encodings of Maxwell shader instructions.
- **libnx** - <https://github.com/switchbrew/libnx>, ISC, and **Ryujinx**, MIT. Where the fields of the audio renderer's lists
  and effects are. No code was taken from either.
- **Khronos Data Format Specification** - <https://registry.khronos.org/DataFormat/>. ASTC and other texture formats.

- **AMD FidelityFX Super Resolution 1.0** - <https://github.com/GPUOpen-Effects/FidelityFX-FSR>, MIT. `fsr.wgsl` follows its two
  shaders.
- **RIFE** by Zhewei Huang and others - <https://github.com/hzwer/ECCV2022-RIFE>, and **rife-ncnn-vulkan** by nihui -
  <https://github.com/nihui/rife-ncnn-vulkan>, both MIT. The network for frame generation, whose weights are in
  `crates/renegaderender/models`.
- **Lossless Scaling** by THS is a commercial program. Nothing of it is in Renegade, which can only use the `Lossless.dll` of
  those who own it.

## Built with

wgpu, egui, winit, wry, gilrs, hidapi, ropus, rusty_h264, rusty_h265, rusty_vp9, vp8-decoder, image, rfd, serde, zune-jpeg and many more. [THIRD-PARTY.md](THIRD-PARTY.md) lists all of them with their
licenses.

Web pages in games are shown by Microsoft Edge WebView2, which is part of Windows. Renegade does not contain it.

Claude by Anthropic helped to write the code and this documentation.

## Tested with

FlappyBirdNX, Super Haxagon, hbmenu, ftpd, ftpd-classic, ftpsrv, NX-Shell, Checkpoint, Moonlight, pNES and DevilutionX.
Thank you to everyone who writes homebrew.

Pokémon Violet is by Game Freak and published by Nintendo and The Pokémon Company. The copy used for testing was dumped from the
developer's own console, too.

Super Mario Odyssey and Super Mario Bros. Wonder are by Nintendo.

Balatro is by LocalThunk and published by Playstack. The copy used for testing was dumped from the developer's own console.

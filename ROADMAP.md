# Road to Super Mario Bros. Wonder

Renegade gets there in small steps. Each ends with something that can be run and checked. Homebrew is the test target until plenty of it works, and
only then Wonder.

## Done

- Guest memory, NSO, NRO and NPDM loading
- ARM64 integer instructions: interpreter and x86-64 JIT
- Kernel: threads, locks, condition variables, events, address arbitration, heap and memory queries
- Floating point and vector instructions, with native fast paths in the JIT for the common ones
- Memory access without page table walks, where the host can map guest memory at its guest addresses
- IPC and the services that the homebrew menu uses, files on the SD card, controllers, touch
- Display, the GPU driver, command lists, the copy engine and a WebGPU window
- hbmenu 3.6.1 draws its menu and starts other programs, at about 20 frames per second
- The 3D engine: macros, clears and draws through WebGPU, with blending, depth, stencil, several color targets, instances,
  mipmaps, and the common texture formats including ASTC
- Shaders from Maxwell to WGSL, with branches, whole numbers and differences between pixels, for the instructions that the
  programs below use
- Sound: `audout` and `audren` with voices, filters and mixes, played on Windows or saved to a file
- Network: sockets and names of the host, off unless `--network` turns it on
- Games as folders with `exefs` and `romfs`, or NSP, XCI and NCA files, if they are already decrypted. Only tried with a
  small test title so far
- A colored log in the terminal, and a font with the console's buttons
- FlappyBirdNX and Super Haxagon can be played. ftpd transfers files. Moonlight, Checkpoint, NX-Shell, pNES, DevilutionX,
  ftpd-classic and ftpsrv show their menus or messages
- Balatro starts, plays its intro and reaches its menu, mostly at 60 frames per second
- One program with a launcher, a menu over the game, gamepads, touchscreens, and keys that can be chosen
- Guest graphics on a thread of their own, shown without leaving the GPU
- SuperTuxKart: menus and races with its own lighting, at about 30 frames per second on a GTX 1660
- Compute programs, storage buffers, images, geometry programs, layered targets, and instances drawn together
- Pipelines built in the background, and kept on disk together with compiled guest code
- Longer traces of compiled code, and loops that keep guest registers in host registers
- Opus, accounts, rumble, motion, an on-screen keyboard, and services for parts of the console that nobody uses
- GPU counters, draws that depend on them, and shaders that jump by a table

## Next

1. **More homebrew**: run more programs, and fix what breaks.
2. **Speed of drawing with the CPU**: vector registers kept in host registers. hbmenu draws this way, and gets about 27
   frames per second.
3. **GPU**: counters that count what can really be seen, where everything counts as seen now, and results of compute
   programs that the CPU sees at once.
4. **Shaders**: the tessellation stages, programs with two vertex shaders, floats of 64 bits, and video instructions.
   Check: Wonder's first frames.
5. **Services**: sound effects, sound on Linux, and what else Wonder asks for.
6. **Speed**: the guest's cores on several host cores.

## Other hosts

- NCE on ARM64 hosts.
- Web: a wasm JIT, only once the project is stable.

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
- The guest's cores on several host cores
- Counters of what can really be seen, corrected later without waiting, and results of compute programs in time for the CPU
- Tessellation, programs with two vertex shaders, and floats of 64 bits. Tessellation together with a geometry program is not
  done, control programs share out at most 16 parts on a side, and fractional spacing uses equal parts
- Updates and add-ons of games, sound effects and splitters
- **Pokémon Violet** starts, plays its story and its films, and lets you walk around, at up to 40 frames per second
- Internal resolution and frame generation, both changed while a game runs
- **The open world of Pokémon Violet** at 25 to 30 frames per second
- Films for the console's video chip: H.264, H.265, VP9 and VP8, and the converter for their colors
- Super Mario Bros. Wonder in its first level, and DirectX 12 as a second choice for all graphics
- Super Mario Odyssey in its first kingdom, at 48 to 59 frames per second
- Programs with 32-bit code, and New Super Mario Bros. U Deluxe as the first game of that kind
- A Mii creator in 3D, and Miis in games, with shapes and textures of our own
- Web pages, the choice of an account, error messages, the screen for controllers, TV mode, and up to eight players
- Vector registers kept in host registers
- Saved moments, AMD FSR, a choice of the graphics interface, cheats and mods, and two more kinds of frame generation

## Next

1. **Pokémon Violet further**: playing on from the first town, and more speed where many people stand together.
   Saved moments that outlast the program are not possible yet, as services would have to be written to disk.
2. **Speed**: Super Mario Odyssey at 60 frames per second, where the game's own code is the limit now, and more room in the open
   world of Pokémon Violet, where reading the lists of commands is.
3. **Films**: a game that uses the console's video chip, as only test films were checked. Then JPEG pictures and old codecs.
4. **Shaders**: video instructions, and the limits of tessellation above.
5. **Services**: sound on Linux, and what else Wonder asks for.
6. **Real games**: more of New Super Mario Bros. U Deluxe, updates, add-ons and all that was only checked with small tests so far.

## Other hosts

- NCE on ARM64 hosts.
- Web: a wasm JIT, only once the project is stable.

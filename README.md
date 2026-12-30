<div align="center">

<img src="docs/media/banner.png" alt="Renegade" width="100%">

# Renegade

**A Nintendo Switch emulator written from scratch in Rust. Everything is high-level emulated, guest code is compiled while it
runs, and all graphics go through WebGPU.**

[![Release](https://img.shields.io/github/v/release/TS-DEV-DEBUG-V2/Renegade?include_prereleases&style=for-the-badge&color=ff2e45&label=release)](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases)
[![Downloads](https://img.shields.io/github/downloads/TS-DEV-DEBUG-V2/Renegade/total?style=for-the-badge&color=ff2e45)](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/TS-DEV-DEBUG-V2/Renegade/build.yml?branch=main&style=for-the-badge&label=build)](https://github.com/TS-DEV-DEBUG-V2/Renegade/actions/workflows/build.yml)
[![License](https://img.shields.io/badge/license-AGPL--3.0-ff2e45?style=for-the-badge)](LICENSE)

![Rust](https://img.shields.io/badge/Rust-1.95-141218?style=for-the-badge&logo=rust&logoColor=white)
![WebGPU](https://img.shields.io/badge/graphics-WebGPU-141218?style=for-the-badge&logo=webgpu&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-x86--64-141218?style=for-the-badge)
![Status](https://img.shields.io/badge/status-early_development-141218?style=for-the-badge)
[![Stars](https://img.shields.io/github/stars/TS-DEV-DEBUG-V2/Renegade?style=for-the-badge&color=141218)](https://github.com/TS-DEV-DEBUG-V2/Renegade/stargazers)
[![Issues](https://img.shields.io/github/issues/TS-DEV-DEBUG-V2/Renegade?style=for-the-badge&color=141218)](https://github.com/TS-DEV-DEBUG-V2/Renegade/issues)

[**Download**](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases) ·
[**Quick start**](#quick-start) ·
[**Compatibility**](docs/COMPATIBILITY.md) ·
[**Architecture**](docs/ARCHITECTURE.md) ·
[**Building**](docs/BUILDING.md) ·
[**FAQ**](docs/FAQ.md)

<img src="docs/media/balatro.gif" alt="Balatro's intro and main menu, running in Renegade" width="85%">

<sub>Balatro, the first commercial game that runs in Renegade.</sub>

</div>

> [!IMPORTANT]
> **Renegade does not enable piracy.** It contains no games, no keys, no firmware and no code of Nintendo, and it does not
> decrypt anything. Use it for homebrew, and for games that you dumped from your own console. Do not ask for games, keys
> or firmware here.

> [!NOTE]
> **Windows only for now, because of development.** Renegade is in early development and is only built and tested on
> 64-bit Windows. Linux is planned next, and much of the code is ready for it. Expect bugs, missing features and games
> that do not start.

## Contents

- [What is Renegade?](#what-is-renegade)
- [Screenshots](#screenshots)
- [Features](#features)
- [What runs](#what-runs)
- [Requirements](#requirements)
- [Quick start](#quick-start)
- [Games and formats](#games-and-formats)
- [Controls](#controls)
- [The launcher](#the-launcher)
- [The menu in games](#the-menu-in-games)
- [Command line](#command-line)
- [Where your data is](#where-your-data-is)
- [How it works](#how-it-works)
- [Performance](#performance)
- [Building from source](#building-from-source)
- [Project layout](#project-layout)
- [Tests](#tests)
- [Roadmap](#roadmap)
- [Known problems](#known-problems)
- [Troubleshooting](#troubleshooting)
- [FAQ](#faq)
- [Contributing](#contributing)
- [Security](#security)
- [Legal](#legal)
- [License](#license)
- [Credits](#credits)
- [Activity](#activity)
- [Star History](#star-history)

## What is Renegade?

Renegade is a new Nintendo Switch emulator. It is not a fork of another emulator and not a static recompiler. The CPU, the
kernel, the system services, the GPU and the shader translator are all written for this project, in about 42,000 lines of
Rust.

Four decisions shape it:

| Decision | Why |
| --- | --- |
| **Everything is HLE** | The console's system software is recreated in Rust. No firmware is needed, loaded or even supported, and calls to the system cost next to nothing. |
| **A JIT for x86-64** | Guest code becomes host code while it runs. A portable interpreter defines what is right, and the JIT is tested against it. |
| **WebGPU only** | One modern graphics API for every host. It also leaves the door open for a web version once the project is stable. |
| **One program** | Launcher, emulator, menus and settings are a single file, and games run in the same window. |

The road leads to **Super Mario Bros. Wonder**, and the dream is **Pokémon Violet**. Neither runs yet. [ROADMAP.md](ROADMAP.md)
says honestly what is missing.

## Screenshots

<div align="center">

### Balatro

| Main menu | Intro |
| :---: | :---: |
| <img src="docs/media/balatro-menu.png" alt="Balatro's main menu"> | <img src="docs/media/balatro-intro.png" alt="Balatro's intro"> |

### The launcher

<sub>These pictures are of version 0.2.0. Since then its buttons have become larger and deeper.</sub>

<img src="docs/media/launcher.gif" alt="The launcher starts, and goes through the library" width="85%">

| Library | Controls |
| :---: | :---: |
| <img src="docs/media/library.png" alt="The library"> | <img src="docs/media/controls.png" alt="The controls page"> |
| **Settings** | **Menu over a running game** |
| <img src="docs/media/settings.png" alt="The settings page"> | <img src="docs/media/menu.png" alt="The menu over a running game"> |

### SuperTuxKart

<img src="docs/media/supertuxkart.png" alt="A race in SuperTuxKart" width="85%">

<sub>The first 3D game that runs in Renegade.</sub>

### Homebrew

<img src="docs/media/flappy.gif" alt="FlappyBirdNX being played" width="60%">

| Super Haxagon | hbmenu |
| :---: | :---: |
| <img src="docs/media/haxagon.png" alt="Super Haxagon"> | <img src="docs/media/hbmenu.png" alt="hbmenu"> |
| **NX-Shell** | **Checkpoint** |
| <img src="docs/media/nxshell.png" alt="NX-Shell"> | <img src="docs/media/checkpoint.png" alt="Checkpoint"> |

</div>

## Features

### CPU

- JIT from ARM64 to x86-64, with native fast paths for whole numbers, floating point and vectors
- Portable interpreter as the reference, for anything that the JIT does not know and for tests
- Guest memory appears at its guest addresses in the host's address space, so most accesses are a single host instruction
- Hot code in longer traces, and loops that keep guest registers in host registers
- AES, SHA and CRC instructions
- Threads of the program on up to four threads of your computer at once
- Write watches: unchanged textures and buffers are not read again

### System

- Threads, locks, condition variables, events, address arbitration, shared memory and memory queries
- More than 100 service names, from `appletOE` and `fsp-srv` to `nvdrv`, `vi`, `hid`, `audren` and `bsd`
- An SD card that is a folder on your computer, which guest paths cannot leave
- Accounts with a name, a picture and saves of their own
- A keyboard on the screen when a game asks for text
- Saves in a folder for each game
- [Updates and add-ons](#updates-and-add-ons) of games
- Programs can start other programs, as hbmenu does
- Sockets and name lookups, switched **off** unless you turn them on

### Graphics

- Maxwell command lists, macros, and the 3D, 2D, copy and inline upload engines
- Shader translation from Maxwell to WGSL, with branches, predicates, condition codes and derivatives
- Blending, depth, stencil, several color targets, instancing and mipmaps
- Common texture formats, including BC1 to BC3 and ASTC
- Compute programs, storage buffers, images, geometry and tessellation programs, and layered targets
- Programs with two vertex shaders, and floats of 64 bits
- Counts of what could really be seen, which never make the GPU wait
- Shaders and compiled game code kept on disk, so that a game starts faster the next time
- Drawing on a thread of its own, and pictures that reach the window without leaving the GPU

### Sound

- `audout`, and `audren` with voices, filters, mixes, splitters and effects such as echoes and halls
- Opus, with a decoder written in Rust
- Recording to a WAV file

### Input

- Gamepads, plugged in at any time, with a dead zone that you can set
- Keyboard, with every key freely chosen
- Rumble, as strong as you like
- Motion: with the mouse, with keys, or with the sensors of a DualShock 4 or DualSense on a cable
- Touchscreens with up to ten fingers, and the mouse as a finger

### Launcher

- Finds homebrew and games in your folders, with covers, authors, versions and time played
- Usable with a mouse, a keyboard, a gamepad or fingers
- 0 % CPU while nothing moves
- Colored log in the terminal, and in a file after every run

## What runs

| Program | State | Notes |
| --- | --- | --- |
| **Balatro** | 🟡 Starts | Intro and main menu work, mostly at 60 FPS. Busy moments of the intro drop to about 30. Not tested further yet |
| **FlappyBirdNX** | 🟢 Playable | 60 FPS. B flaps, which is Z on the keyboard |
| **Super Haxagon** | 🟢 Playable | 60 FPS |
| **SuperTuxKart** | 🟡 Runs | Menus and races in 3D, at 30 FPS, which is its own limit |
| **ftpd** | 🟢 Works | Transfers files, needs the network turned on |
| **hbmenu** | 🟡 Works | Starts other programs. Slow at about 27 FPS, as it draws with the CPU |
| **NX-Shell, Checkpoint, Moonlight, pNES** | 🟡 Menus | They start and show their menus |
| **DevilutionX, ftpd-classic, ftpsrv** | 🟡 Starts | They show their first screen |
| **Super Mario Bros. Wonder** | ⚪ Not yet | The goal |
| **Pokémon Violet** | ⚪ Not yet | The dream |

More in [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md). Reports are welcome, also about things that do **not** run.

## Requirements

| | Needed |
| --- | --- |
| **System** | 64-bit Windows 10 or 11 |
| **CPU** | x86-64. Four cores are good to have, but the speed of a single one still matters most |
| **GPU** | One with Direct3D 12 and a current driver |
| **Memory** | 8 GB recommended. Balatro makes Renegade use about 0.8 GB |

Renegade is developed on an 8-thread CPU with an NVIDIA GeForce GTX 1660. Other computers have not been tested, so please
[tell how it goes on yours](https://github.com/TS-DEV-DEBUG-V2/Renegade/issues/new/choose).

## Quick start

1. Download the ZIP from the [releases](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases), and unpack it anywhere.
2. Start `renegade.exe`. A terminal with the log opens next to the launcher.
   Windows may warn about an unknown publisher, because the program is not signed.
3. Choose **Add a folder**, and pick the one with your homebrew or decrypted games.
4. Pick something, and choose **Play**.
5. Press **Esc** in a game for the menu.

There is nothing to install, no firmware and no key file. To update, replace `renegade.exe`. To remove Renegade, delete it.
Your saves stay, see [where your data is](#where-your-data-is).

New here and nothing to play? Homebrew such as [Super Haxagon](https://github.com/RedTopper/Super-Haxagon) is free and a good
first test.

## Games and formats

| Format | What it is | Opens |
| --- | --- | --- |
| `.nro` | Homebrew | Yes |
| Folder with `exefs/` and `romfs/` | An unpacked game | Yes |
| `.nsp`, `.xci`, `.nca` | A packed game | Only if the content is **already decrypted** |
| Encrypted files | | No. They show in the library as encrypted, and do not start |

Renegade never reads key files and has no code that decrypts games. That is a decision, not a missing feature, so please do
not ask for it.

A game folder looks like this:

```text
My Game/
├── exefs/
│   ├── main
│   ├── main.npdm
│   ├── rtld
│   ├── sdk
│   └── subsdk0 ...
├── romfs/            or a romfs.bin file
└── cover.jpg         optional, a cover for the launcher
```

### Updates and add-ons

Renegade uses them if they lie next to the game. Like games, they have to be decrypted already. They do not show up in the
library, and the log says which ones were found.

| | Next to a file such as `game.nsp` | In a game folder |
| --- | --- | --- |
| **Update** | `game.update.nsp`, `.xci` or `.nca`, or a folder `game.update/` with it inside | `update.nsp`, or a folder `update/` |
| **Add-ons (DLC)** | `game.dlc.nsp`, `.xci` or `.nca`, or a folder `game.dlc/` with any number of them | `dlc.nsp`, or a folder `dlc/` |

- An `update/` folder can also have the update's own `exefs/` and `romfs/`.
- A packed update only has what changed in the data, so it needs the game as a packed file too. For a game folder, extract the
  update together with the game.
- An extracted add-on is a folder named after its number, such as `dlc/0100000000011001/`, with its files or a `romfs/` inside.

## Controls

These are the original ones. Everything on the console can be changed on the **Controls** page, and what you press there is
only tried out.

| Console | Keyboard | Gamepad (by place) |
| --- | --- | --- |
| A | X | Right |
| B | Z | Bottom |
| X | S | Top |
| Y | A | Left |
| Directions | Arrows | D-pad |
| L / R | Q / W | LB / RB |
| ZL / ZR | 1 / 2 | LT / RT |
| Plus / Minus | Enter / Backspace | Start / Select |
| Left stick | I J K L | Left stick |
| Right stick | T F G H | Right stick |
| Press the sticks | U / R | Press the sticks |
| Tilt | V, or hold the right mouse button and move | Sensors, if it has them |
| Shake | Space | Sensors, if it has them |

| Renegade | Keyboard | Gamepad | Touch |
| --- | --- | --- | --- |
| Menu | Esc | Home, or both sticks pressed | Four fingers |
| Show the speed | F3 | | |
| Full screen | F11 | | |
| Save a picture | F12 | | |
| Next page of the launcher | Page Down | RB | Tap it |
| Page before | Page Up | LB | Tap it |

Letters on gamepads differ from maker to maker, so Renegade goes by where a button is. The A of the console is on the right,
where an Xbox gamepad has its B.

## The launcher

- **Library:** your programs, the ones played last first. Type in the search field to find one. Double-click starts it.
- **Controls:** a controller that lights up with whatever you press, the dead zone, and a list of all keys and buttons.
  Click one to change it. Hold B on a gamepad, or press Esc, to leave.
- **At the top right:** Renegade's page on GitHub, who plays, and full screen.
- **Settings:** accounts, game folders, volume, vibration, speed display, mouse as a finger, full screen, network, animations, and how much the
  terminal tells.

A game without a cover gets one made from its name. To give it a real one, put `cover.jpg` into its folder, or a `.jpg` with
the same name next to its file.

## The menu in games

**Esc** pauses the game, which then needs no CPU at all. From there you can go on, save a picture, change to full screen,
restart, change settings and controls, or go back to the library.

## Command line

```text
renegade [options] [file.nro, .nsp, .xci or game folder]
```

Without a file the launcher opens. With one, it starts at once.

| Option | Meaning |
| --- | --- |
| `--sd <folder>` | The SD card. By default the folder that the program is in. The program has to be inside |
| `--interpreter` | Do not use the JIT. Very slow, but useful to find JIT bugs |
| `--cores <1 to 4>` | How many threads of this computer may run the program. By default as many as there is room for |
| `--network <off\|local\|open>` | `local` lets programs connect to others. `open` also lets others connect to them |
| `--volume <0 to 100>` | How loud it is |
| `--fullscreen` | Start without a window frame |
| `--log <quiet\|normal\|all>` | How much to tell in the terminal |
| `--log-file <file.txt>` | Also write the log to this file |
| `--sound <file.wav>` | Save the sound instead of playing it |
| `--screenshot <file.png>` | Run for some seconds without a window, and save the last picture |
| `--seconds <n>` | How long that is, 5 by default |
| `--press <button>@<n>` | Press a button after n seconds of such a run, as in `A@2.5`. Can be repeated |

Options only count for that run, and do not change your settings.

## Where your data is

| | Windows |
| --- | --- |
| Everything | `%APPDATA%\Renegade` |
| Saves | `saves\<program id>` |
| Settings and time played | `settings.json` |
| Shaders and compiled code of each game, which can be deleted | `cache` |
| Pictures | `screenshots` |
| Log of the last run | `last-run.txt` |

It is separate from the program, so deleting or replacing Renegade never deletes a save. Set the environment variable
`RENEGADE_DATA` to keep it somewhere else, such as on a USB stick.

Renegade sends nothing about you anywhere. It has no telemetry, no online accounts and no update check. The network is only used by
programs that you run, and only after you turn it on.

## How it works

```mermaid
flowchart LR
    G[Game or homebrew] --> L[renegadeloader]
    L --> K[renegadekernel<br>threads, memory, services]
    K <--> C[renegadecpu<br>JIT and interpreter]
    K --> M[renegademaxwell<br>GPU engines, shaders to WGSL]
    M --> R[renegaderender<br>WebGPU, own thread]
    R --> W[Window]
    K --> S[Sound]
    I[Gamepad, keys, touch] --> K
```

1. The **loader** opens the package, checks it, and puts the code into guest memory.
2. The **CPU** compiles blocks of ARM64 into x86-64 the first time they run. Later they run at once.
3. When the game calls the system, the **kernel** answers in Rust. There is no guest operating system underneath.
4. The game writes command lists for its GPU. **Maxwell** reads them as the hardware would, and translates shaders to WGSL.
5. The **renderer** draws through WebGPU on another thread, while the game already works on its next frame.
6. The picture goes straight from the GPU to the window.

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) goes through each part in detail.

## Performance

Measured on the development computer (GeForce GTX 1660), with version 0.3.0:

| | Speed |
| --- | --- |
| FlappyBirdNX | 60 FPS |
| SuperTuxKart, in a race | about 30 FPS, its own limit |
| Balatro, main menu | about 60 FPS |
| Balatro, busiest part of the intro, 140 draws a frame | about 30 FPS |
| Balatro, loading | about 15 seconds |
| hbmenu | about 27 FPS |
| Launcher or paused game | 0 % CPU |

The limit today is the guest's CPU. The threads of a program run on up to **four** threads of the host. That helps programs
that share out their work, as Balatro does while it loads. SuperTuxKart does nearly everything on one thread, and is not any
faster with it.

## Building from source

```powershell
git clone https://github.com/TS-DEV-DEBUG-V2/Renegade
cd Renegade
rustup default stable-x86_64-pc-windows-gnu
cargo build --release
target\release\renegade.exe
```

`cargo build --profile quick` compiles faster and runs almost as fast. [docs/BUILDING.md](docs/BUILDING.md) has the details,
the icon, and the release script.

## Project layout

| Path | Contents |
| --- | --- |
| [`crates/renegade`](crates/renegade) | The program: launcher, window, menus, input, sound and settings |
| [`crates/renegadecpu`](crates/renegadecpu) | Guest memory, ARM64 decoding, interpreter and JIT |
| [`crates/renegadekernel`](crates/renegadekernel) | The Horizon kernel and all services |
| [`crates/renegademaxwell`](crates/renegademaxwell) | GPU command lists, engines, memory layouts and shaders |
| [`crates/renegaderender`](crates/renegaderender) | WebGPU drawing, and showing pictures |
| [`crates/renegadeloader`](crates/renegadeloader) | NRO, NSO, NSP, XCI, NCA, NPDM and RomFS |
| [`crates/renegadelog`](crates/renegadelog) | The log in the terminal |
| [`docs`](docs) | Documentation and pictures |
| [`tools`](tools) | Helpers for working on Renegade |

## Tests

```powershell
cargo test --workspace --profile quick
```

172 tests cover the CPU, kernel, loaders, GPU engines, shaders and menus. The JIT runs the same guest programs as the
interpreter, and both have to end in the same state. Drawing tests use the real GPU and look at the pixels. No test needs a
game.

## Roadmap

- [x] Memory, interpreter and x86-64 JIT
- [x] Kernel and the services that homebrew needs
- [x] 3D engine, shader translation, 2D and copy engines
- [x] Sound, network, gamepads and touch
- [x] Launcher, menu and settings in one program
- [x] First commercial game reaches its menu
- [x] Shaders and pipelines built in the background, and kept on disk
- [x] 3D, cube and array textures, compute and geometry shaders
- [x] First 3D game
- [x] Accounts, rumble and motion
- [x] A host thread for each guest core
- [x] Tessellation, two vertex shaders, floats of 64 bits
- [x] Updates and add-ons
- [ ] Films
- [ ] Balatro from start to end
- [ ] Vector registers kept in host registers
- [ ] Linux
- [ ] Super Mario Bros. Wonder
- [ ] ARM64 hosts, running guest code natively (NCE)
- [ ] Pokémon Violet

No dates, as this is a hobby. [ROADMAP.md](ROADMAP.md) has the long version, [CHANGELOG.md](CHANGELOG.md) what has changed.

## Known problems

- Most commercial games do not start, as parts of the GPU and some services are missing.
- Films inside games stay dark, as they are not decoded yet.
- Updates, add-ons, tessellation and most sound effects were only checked with small tests, not with a commercial game.
- The first seconds of a game can stutter while pipelines are built.
- hbmenu, and others that draw with the CPU, are slow.
- Clocks of the guest are in UTC.
- Touch and gamepads have been tried on little hardware. Rumble and motion are new, and have not been felt on a real
  gamepad yet.
- Keeping the compiled code of a large game takes 100 to 140 MB.

## Troubleshooting

**The window stays black, or there is no usable GPU.** Update the driver of your graphics card. Renegade needs Direct3D 12.

**A game does not start.** Look at the red and yellow lines in the terminal, or in `%APPDATA%\Renegade\last-run.txt`.

**It says that a file is encrypted.** Then it is, and Renegade cannot open it.

**It is slow.** Set *Terminal* in the settings to *Normal*, as *All* costs speed. Plug in the charger of a laptop.

**A program cannot reach the network.** Set *Network* to *Local* in the settings.

More in [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md).

## FAQ

<details>
<summary><b>Do I need firmware or keys?</b></summary>
<br>
No. Renegade has no use for either, and never reads them.
</details>

<details>
<summary><b>Where do I get games?</b></summary>
<br>
From your own console and your own cartridges and purchases. Please do not ask for links.
</details>

<details>
<summary><b>Can you add decryption?</b></summary>
<br>
No. It is left out on purpose.
</details>

<details>
<summary><b>When does my favourite game work?</b></summary>
<br>
Nobody knows. Balatro came first because it is small. Large 3D games need much more of the GPU.
</details>

<details>
<summary><b>Is this a fork of yuzu, Ryujinx or another emulator?</b></summary>
<br>
No. The code is new. What was studied is in the <a href="CREDITS.md">credits</a>.
</details>

<details>
<summary><b>Why WebGPU and not Vulkan?</b></summary>
<br>
It is one clean API that runs on Direct3D 12, Vulkan and Metal, and in browsers.
</details>

<details>
<summary><b>Will there be an Android, Mac or web version?</b></summary>
<br>
Maybe later. Windows first, then Linux, then ARM64.
</details>

[docs/FAQ.md](docs/FAQ.md) has more.

## Contributing

Help is very welcome: code, reports, tests on other hardware, documentation. Start with [CONTRIBUTING.md](CONTRIBUTING.md).
Everyone follows the [code of conduct](CODE_OF_CONDUCT.md).

Two rules have no exceptions: no leaked or proprietary material, and no links to games, keys or firmware.

## Security

Games and homebrew are programs, and files can be made to do harm. If you find a way out of the emulator, please report it
privately as [SECURITY.md](SECURITY.md) describes.

## Legal

Renegade is an independent project. It is not affiliated with, sponsored by or endorsed by Nintendo, NVIDIA or any game
publisher. Nintendo Switch is a trademark of Nintendo. Names, pictures and trademarks of games belong to their owners, and
are only shown to tell what runs. Balatro is by LocalThunk and published by Playstack.

Renegade contains no copyrighted material of Nintendo. It is made for homebrew, and for playing games that you own. What you
may do with your own games depends on where you live, and is your responsibility.

## License

© 2026 TS-DEV-DEBUG-V2

Renegade is free software under the [GNU Affero General Public License, version 3](LICENSE). You may use, study, change and
share it. If you share a changed version, also over a network, you have to share its source code under the same license.
There is no warranty.

The libraries inside have their own licenses, listed in [THIRD-PARTY.md](THIRD-PARTY.md).

## Credits

- **TS-DEV-DEBUG-V2**, who makes Renegade
- **[Switchbrew](https://switchbrew.org)**, whose documentation of Horizon OS makes projects like this possible
- **[SwitchRecomp by MZ Labs](https://github.com/Dekopon-dev/SwitchRECOMP-Tool/)**, whose runtime was studied
- **NVIDIA** and **[Mesa](https://mesa3d.org)**, for open documentation of the GPU
- **[wgpu](https://github.com/gfx-rs/wgpu)**, **[egui](https://github.com/emilk/egui)**,
  **[winit](https://github.com/rust-windowing/winit)** and **[gilrs](https://gitlab.com/gilrs-project/gilrs)**
- Everyone who writes homebrew. Without it there would be nothing to test with

Written with the help of Claude. The full list is in [CREDITS.md](CREDITS.md).

## Activity

![Alt](https://repobeats.axiom.co/api/embed/3f3627336136489978d3e190bbb7ffac2f86bc36.svg "Repobeats analytics image")

## Star History

<a href="https://www.star-history.com/?repos=ts-dev-debug-v2%2Frenegade&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=ts-dev-debug-v2/renegade&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=ts-dev-debug-v2/renegade&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=ts-dev-debug-v2/renegade&type=date&legend=top-left" />
 </picture>
</a>

<div align="center">
<br>
<img src="docs/media/logo.png" alt="" width="72">
<br><br>
<b>If you like where this goes, leave a star.</b>
</div>

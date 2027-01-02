<div align="center">
  <img src="docs/media/banner.png" alt="Renegade" width="100%">
</div>

<h1 align="left">
  <img src="docs/media/wgpu.png" width="200" align="right" alt="WebGPU">
  Renegade
  &emsp;&emsp;&emsp;&emsp;&emsp;&emsp;&emsp;
  <img src="docs/media/githubcat.png" width="200" align="middle" alt="GitHub Cat">
  <br clear="all">
</h1>

<div align="center">

**A Nintendo Switch emulator written from scratch in Rust. Everything is high-level emulated, guest code is compiled while it
runs, and all graphics go through WebGPU.**

[![Release](https://img.shields.io/github/v/release/TS-DEV-DEBUG-V2/Renegade?label=release&style=for-the-badge&color=ff2e45&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases)
[![Downloads](https://img.shields.io/github/downloads/TS-DEV-DEBUG-V2/Renegade/total?style=for-the-badge&color=8a2be2&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/TS-DEV-DEBUG-V2/Renegade/build.yml?branch=main&label=build&style=for-the-badge&logo=githubactions&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/actions/workflows/build.yml)
[![license](https://img.shields.io/badge/license-AGPL--3.0-a42e2b?style=for-the-badge&logo=gnu&logoColor=white)](LICENSE)
[![Stars](https://img.shields.io/github/stars/TS-DEV-DEBUG-V2/Renegade?style=for-the-badge&color=f5b301&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/stargazers)

![Rust](https://img.shields.io/badge/Rust-1.95-ce422b?style=for-the-badge&logo=rust&logoColor=white)
![graphics](https://img.shields.io/badge/graphics-WebGPU-005a9c?style=for-the-badge&logo=webgpu&logoColor=white)
![Vulkan](https://img.shields.io/badge/Vulkan-supported-a41e22?style=for-the-badge&logo=vulkan&logoColor=white)
![DirectX 12](https://img.shields.io/badge/DirectX_12-supported-107c10?style=for-the-badge)
![guest](https://img.shields.io/badge/guest-ARM64_and_ARM32-0091bd?style=for-the-badge&logo=arm&logoColor=white)
![system](https://img.shields.io/badge/system-100%25_HLE-ff6f00?style=for-the-badge)

[![Made with Rust](https://forthebadge.com/images/badges/made-with-rust.svg)](https://www.rust-lang.org)
[![Open source](https://forthebadge.com/images/badges/open-source.svg)](https://github.com/TS-DEV-DEBUG-V2/Renegade)
[![Built with love](https://forthebadge.com/images/badges/built-with-love.svg)](#contributing)

<img src="docs/media/evil.gif" height="48" align="middle"><img src="https://skillicons.dev/icons?i=rust,windows,github,githubactions,git,python" align="middle" alt="Rust, Windows, GitHub, GitHub Actions, Git, Python"><img src="docs/media/tux.gif" height="48" align="middle">

<a href="LICENSE"><img src="https://www.gnu.org/graphics/agplv3-with-text-162x68.png" alt="GNU AGPLv3: Free as in Freedom" width="162"></a>

<div align="center">
  <img src="docs/media/renegade.gif" alt="Renegade">
</div>

[**Download**](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases) ·
[**Website**](https://ts-dev-debug-v2.github.io/Renegade/) ·
[**Quick start**](#quick-start) ·
[**Compatibility**](docs/COMPATIBILITY.md) ·
[**Architecture**](docs/ARCHITECTURE.md) ·
[**Building**](docs/BUILDING.md) ·
[**FAQ**](docs/FAQ.md)

<img src="docs/media/violet-world.gif" alt="Pokémon Violet in the window of Renegade: walking, pausing with the menu, and going on" width="85%">

<sub>The open world of Pokémon Violet, paused and continued in Renegade.</sub>

</div>

> [!IMPORTANT]
> **Renegade does not enable piracy.** It contains no games, no keys, no firmware and no code of Nintendo, and it does not
> decrypt anything. Use it for homebrew, and for games that you dumped from your own console. Do not ask for games, keys
> or firmware here.

> [!NOTE]
> **Windows only for now, because of development.** Renegade is young and is only built and tested on
> 64-bit Windows. Linux is planned next, then Xbox Series X/S (dev mode), then Android, then maybe Mac and IOS, and much of the code is ready for it. Expect bugs, missing features and games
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

![JIT](https://img.shields.io/badge/JIT-x86--64-7b2ff7?style=flat)
![keys and firmware](https://img.shields.io/badge/keys_and_firmware-not_needed-00a67e?style=flat)
![piracy](https://img.shields.io/badge/piracy-no-d7263d?style=flat)
[![Project status: active](https://www.repostatus.org/badges/latest/active.svg)](https://www.repostatus.org/#active)

Renegade is a new Nintendo Switch emulator. It is not a fork of another emulator and not a static recompiler. The CPU, the
kernel, the system services, the GPU and the shader translator are all written for this project, in about 78,000 lines of
Rust.

Four decisions shape it:

| Decision | Why |
| --- | --- |
| **Everything is HLE** | The console's system software is recreated in Rust. No firmware is needed, loaded or even supported, and calls to the system cost next to nothing. |
| **A JIT for x86-64** | Guest code becomes host code while it runs. A portable interpreter defines what is right, and the JIT is tested against it. |
| **WebGPU only** | One modern graphics API for every host. It also leaves the door open for a web version once the project is stable. |
| **One program** | Launcher, emulator, menus and settings are a single file, and games run in the same window. |

The dream was **Pokémon Violet**, and it runs: you make your character, see the story begin, and walk out into the open world at
25 to 30 FPS. The console has 30.
**Super Mario Bros. Wonder** runs, too, through its first level. [ROADMAP.md](ROADMAP.md) says honestly what is missing.

### Why "Renegade"?

Because it is "rebelling" against Nintendo. The quotes are there for a reason: Nintendo does not like emulators, but this one is
legal. It has none of their code, breaks no protection, and only runs what you bring from your own console. The rebellion is
that you play your own games where you want to.

## Screenshots

Every game that newly starts in Renegade gets its place here.

<div align="center">

### Pokémon Violet

<sub>The star of Renegade, and the first large commercial 3D game that runs in it.</sub>

<img src="docs/media/violet-world.png" alt="Rain over the garden in Pokémon Violet, with palms and the sea behind it" width="85%">

<sub>The open world, at 28 to 30 FPS on a GeForce GTX 1660.</sub>

| At home | Off into the world |
| :---: | :---: |
| <img src="docs/media/violet-house.png" alt="In front of the house"> | <img src="docs/media/violet-run.png" alt="Running away from the house"> |
| **Down to the sea** | **Paused** |
| <img src="docs/media/violet-sea.png" alt="Running toward the sea, with a lit house on the coast"> | <img src="docs/media/menu.png" alt="The menu of Renegade over the game"> |

### Pokémon Legends: Z-A

<img src="docs/media/za-face.png" alt="The player running along the platform beside the train in Lumiose City" width="85%">

<sub>The opening at Lumiose Station is playable in Renegade 1.0.5. The player used to arrive with only a bag visible.</sub>

| On the platform | Talking to a passenger |
| :---: | :---: |
| <img src="docs/media/za-walking.png" alt="Running past the stone arches and benches on the platform"> | <img src="docs/media/za-dialogue.png" alt="A passenger describes the view from the train near the station gates"> |

### Super Mario Bros. Wonder

<img src="docs/media/wonder.gif" alt="Toad jumping through the first level in the window of Renegade, paused and continued" width="85%">

<sub>The first level, up to where the title appears.</sub>

| The first level | The title |
| :---: | :---: |
| <img src="docs/media/wonder-level.png" alt="Toad under a tree full of coins"> | <img src="docs/media/wonder-title.png" alt="The title of the game above the level"> |

### Super Mario Odyssey

<img src="docs/media/odyssey.png" alt="Mario in the Cap Kingdom under a huge moon, in the window of Renegade" width="85%">

<sub>Mario in the Cap Kingdom, at about 50 FPS.</sub>

### New Super Mario Bros. U Deluxe

<sub>At 60 FPS. The first game with 32-bit code.</sub>

| The story at the start | The first level |
| :---: | :---: |
| <img src="docs/media/mario-u.png" alt="An airship with a huge mechanical arm in front of the castle"> | <img src="docs/media/mario-u-level.png" alt="Mario below two question blocks, one of them used"> |

### Balatro

<sub>The FIRST commercial game to boot in Renegade.</sub>

<img src="docs/media/balatro.gif" alt="Balatro's intro and main menu, running in Renegade" width="85%">

| Main menu | Intro |
| :---: | :---: |
| <img src="docs/media/balatro-menu.png" alt="Balatro's main menu"> | <img src="docs/media/balatro-intro.png" alt="Balatro's intro"> |

### The launcher

| Library | Controls |
| :---: | :---: |
| <img src="docs/media/library.png" alt="The library"> | <img src="docs/media/controls.png" alt="The controls page"> |
| **Settings** | **Menu over a running game** |
| <img src="docs/media/settings.png" alt="The settings page"> | <img src="docs/media/menu.png" alt="The menu over a running game"> |

### SuperTuxKart

<img src="docs/media/supertuxkart.png" alt="A race in SuperTuxKart" width="85%">

<sub>The first 3D game to boot in Renegade.</sub>

### Homebrew

<img src="docs/media/flappy.png" alt="FlappyBirdNX being played" width="60%">

| Super Haxagon | hbmenu |
| :---: | :---: |
| <img src="docs/media/haxagon.png" alt="Super Haxagon"> | <img src="docs/media/hbmenu.png" alt="hbmenu"> |
| **NX-Shell** | **Checkpoint** |
| <img src="docs/media/nxshell.png" alt="NX-Shell"> | <img src="docs/media/checkpoint.png" alt="Checkpoint"> |

</div>

## Features

![video](https://img.shields.io/badge/video-H.264_HEVC_VP9_VP8-e91e63?style=flat)
![frame generation](https://img.shields.io/badge/frame_generation-yes-00bcd4?style=flat)
![Miis](https://img.shields.io/badge/Miis-in_3D-ff9800?style=flat)
![saves](https://img.shields.io/badge/saves-import_yours-3f51b5?style=flat)
![web pages](https://img.shields.io/badge/web_pages-Edge_WebView2-0a84ff?style=flat)

### CPU

- JIT from ARM64 to x86-64, with native fast paths for whole numbers, floating point and vectors
- Programs with 32-bit code, ARM and Thumb, through the same JIT. New Super Mario Bros. U Deluxe uses it
- Vector registers that stay in those of your computer between instructions
- Portable interpreter as the reference, for anything that the JIT does not know and for tests
- Guest memory appears at its guest addresses in the host's address space, so most accesses are a single host instruction
- Hot code in longer traces, and loops that keep guest registers in host registers
- AES, SHA and CRC instructions
- Threads of the program on up to four threads of your computer at once
- Threads of the emulator placed on cores by what they do
- Write watches: unchanged textures and buffers are not read again

### System

- Threads, locks, condition variables, events, address arbitration, shared memory and memory queries
- More than 100 service names, from `appletOE` and `fsp-srv` to `nvdrv`, `vi`, `hid`, `audren` and `bsd`
- An SD card that is a folder on your computer, which guest paths cannot leave
- Accounts with a name, a picture and saves of their own
- A **Mii creator** in the launcher that shows your Mii in 3D, and Miis in games, with shapes and textures of our own
- A keyboard on the screen when a game asks for text
- Web pages that games open, such as manuals, shown by the browser that is part of Windows
- The question who plays, error messages, and the screen for controllers
- Notices in the corner, as for saved pictures and gamepads that come and go
- **TV mode**, where games draw as if the console was in its dock
- Saves in a folder for each game
- [Updates and add-ons](#updates-and-add-ons) of games
- **Saved moments:** F5 keeps everything as it is, and F9 goes back to it, as often as you like until the game closes
- Copies of your saves, made before a game starts
- Fast forward, language and region
- Cheats in the format that consoles use, and mods that replace files or change code
- Programs can start other programs, as hbmenu does
- Sockets and name lookups, switched **off** unless you turn them on

### Graphics

- Maxwell command lists, macros, and the 3D, 2D, copy and inline upload engines
- Shader translation from Maxwell to WGSL, with branches, predicates, condition codes and derivatives
- Blending, depth, stencil, several color targets, instancing and mipmaps
- **3D resolution** from 33 % to 600 %, changed while a game runs
- **AMD FidelityFX Super Resolution**, for a sharp picture from fewer pixels, and two upscalers of Renegade's own
- **Frame generation:** pictures between those of the game, by mixing, by following what moves, with the RIFE neural network, or
  with your own copy of Lossless Scaling, up to 8 times as many
- A choice of what WebGPU runs on: Vulkan or DirectX 12, and which graphics card
- Sharper textures at an angle than the game asks for, and your own brightness, contrast and saturation
- Common texture formats, including BC1 to BC7, ASTC, ETC2 and EAC
- **Debug views:** boxes, wires, how often each pixel is drawn, and a color for each draw
- Compute programs, storage buffers, images, geometry and tessellation programs, and layered targets
- Programs with two vertex shaders, and floats of 64 bits
- Counts of what could really be seen, which never make the GPU wait
- Shaders, finished and ready for the driver, its pipelines and compiled game code kept on disk, so that a game starts faster the next time.
  Many are compiled at once
- **Films for the console's video chip:** H.264, H.265 with 8 and 10 bits, VP9 and VP8, and the converter that gives them their
  colors. All decoders are written in Rust, and run on threads of their own
- Drawing on a thread of its own, and pictures that reach the window without leaving the GPU

### Sound

- `audout`, and `audren` with voices, filters, mixes, splitters and effects such as echoes and halls
- Opus, with a decoder written in Rust
- Recording to a WAV file

### Input

- Gamepads, plugged in at any time, with a dead zone that you can set
- Up to eight players, each with a gamepad that shakes for them alone. The first one can have the keyboard
- Keyboard, with every key freely chosen
- Rumble, as strong as you like, and a place to try the motors and the motion sensors
- Motion: with the mouse, with keys, or with the sensors of a DualShock 4 or DualSense on a cable
- Touchscreens with up to ten fingers, and the mouse as a finger

### Launcher

- Finds homebrew and games in your folders, with covers, authors, versions and time played
- Usable with a mouse, a keyboard, a gamepad or fingers
- 0 % CPU while nothing moves
- Colored log in the terminal, with the module of the source that tells it, such as `renegaderender::render::scaled`, and in
  a file after every run

## What runs

| Program | State | Notes |
| --- | --- | --- |
| **Pokémon Violet** | 🟡 In game | The star. Title, character, story, films, home, the village of Cabo Poco at 30 FPS, and the open world at 28 to 30. The Switch has 30. Slower where many people stand together. The whole game was not played yet |
| **Pokémon Legends: Z-A** | 🟡 In game | The station opening is playable in 1.0.5. The player, walls and roof supports now appear as you move around the platform. Walking, camera controls and conversations work. Later areas and battles are untested |
| **Balatro** | 🟡 Starts | The first commercial game to boot. Intro and main menu work, mostly at 60 FPS. Busy moments of the intro drop to about 30. And ingame works |
| **FlappyBirdNX** | 🟢 Playable | 60 FPS. B flaps, which is Z on the keyboard |
| **Super Haxagon** | 🟢 Playable | 60 FPS |
| **SuperTuxKart** | 🟡 Runs | The first 3D game to boot. Menus and races in 3D, at 30 FPS, which is its own limit |
| **ftpd** | 🟢 Works | Transfers files, needs the network turned on |
| **hbmenu** | 🟡 Works | Starts other programs. Slow at about 27 FPS, as it draws with the CPU |
| **NX-Shell, Checkpoint, Moonlight, pNES** | 🟡 Menus | They start and show their menus |
| **DevilutionX, ftpd-classic, ftpsrv** | 🟡 Starts | They show their first screen |
| **Super Mario Bros. Wonder** | 🟡 In game | Title, choosing a character, and the first level, at 60 FPS. What comes later is not tested |
| **Super Mario Odyssey** | 🟡 In game | Title, films, and the start of the Cap Kingdom, at 48 to 59 FPS. The Switch has 60. The mode for two players works. What comes later is not tested |
| **New Super Mario Bros. U Deluxe** | 🟡 In game | Menus, the story at the start, the map, and the beginning of the first level, at 60 FPS. The first commercial game with 32-bit code. What comes later is not tested |

More in [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md). Reports are welcome, also about things that do **not** run.

## Requirements

[![Windows](https://badgen.net/badge/icon/Windows%2010%20and%2011?icon=windows&label&color=blue)](#requirements)
![NVIDIA](https://img.shields.io/badge/NVIDIA-GTX_1660_tested-76b900?style=flat&logo=nvidia&logoColor=white)
![Linux](https://img.shields.io/badge/Linux-planned-fcc624?style=flat&logo=linux&logoColor=black)
![Android](https://img.shields.io/badge/Android-maybe_later-3ddc84?style=flat&logo=android&logoColor=white)

| | Needed |
| --- | --- |
| **System** | 64-bit Windows 10 or 11 |
| **CPU** | x86-64. Four cores are good to have, but the speed of a single one still matters most |
| **GPU** | One with Vulkan or Direct3D 12 and a current driver |
| **Memory** | 8 GB for small games, 16 GB for large ones |

Renegade is developed on an 8-thread CPU with an NVIDIA GeForce GTX 1660. Other computers have not been tested, so please
[tell how it goes on yours](https://github.com/TS-DEV-DEBUG-V2/Renegade/issues/new/choose).

## Quick start

[![Release](https://badgen.net/github/release/TS-DEV-DEBUG-V2/Renegade?icon=github&color=pink)](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases/latest)
[![Latest downloads](https://img.shields.io/github/downloads/TS-DEV-DEBUG-V2/Renegade/latest/total?style=flat&color=8a2be2&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases/latest)
[![Release date](https://img.shields.io/github/release-date/TS-DEV-DEBUG-V2/Renegade?style=flat&color=009688&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases)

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

The easy way: choose a game in the library, open its options with **F10** or **+**, and add files or folders under *Updates and
add-ons*. They can be anywhere, stay where they are, and each has a switch. Only one update is used at a time. What belongs to
another game, or is still encrypted, is refused. They count from the next start of the game on.

Those that lie next to a game are found without that. Like games, they have to be decrypted already. They do not show up in the
library, and the log says which ones were found.

| | Next to a file such as `game.nsp` | In a game folder |
| --- | --- | --- |
| **Update** | `game.update.nsp`, `.xci` or `.nca`, or a folder `game.update/` with it inside | `update.nsp`, or a folder `update/` |
| **Add-ons (DLC)** | `game.dlc.nsp`, `.xci` or `.nca`, or a folder `game.dlc/` with any number of them | `dlc.nsp`, or a folder `dlc/` |

- An `update/` folder can also have the update's own `exefs/` and `romfs/`.
- A packed update only has what changed in the data, so it needs the game as a packed file too. For a game folder, extract the
  update together with the game.
- An extracted add-on is a folder named after its number, such as `dlc/0100000000011001/`, with its files or a `romfs/` inside.

### Mods and cheats

Mods can be added in the options of a game, from a folder or a ZIP file, and turned on and off there. The folders that are
around most of them, such as `atmosphere/contents/<program id>`, do not matter.

Mods and cheats are in `%APPDATA%\Renegade\mods\<program id>`, and look as they do for consoles, so what is made for those works.

| | Where |
| --- | --- |
| **Mods** | A folder with a name of your choice. `romfs/` in it has files that replace or add to those of the game. `exefs/` has whole programs, or patches as `.ips` or `.pchtxt`, named after the build they are for |
| **Cheats** | `cheats/<build id>.txt`, in that folder or in the one of a mod |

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
| Save this moment, and go back to it | F5 and F9 | In the menu | In the menu |
| Fast forward | Hold Tab | | |
| Go through menus | Arrows, Enter | D-pad or left stick, A and B as printed on it | Tap |
| Next page | Page Down | RB | Tap it |
| Page before | Page Up | LB | Tap it |

Letters on gamepads differ from maker to maker, so games go by where a button is. The A of the console is on the right,
where an Xbox gamepad has its B. Only in menus of Renegade itself the printed letters count.

## The launcher

- **Library:** your programs, the ones played last first. Type in the search field to find one. Double-click starts it.
- **Controls:** a controller that lights up with whatever you press, the dead zone, and a list of all keys and buttons.
  At the top of it you can try out vibration and see how the gamepad is tilted. Click one to change it. Hold B on a gamepad, or press Esc, to leave.
- **Miis:** make figures: face, hair, eyes, glasses and more, or let it surprise you. One can be the picture of your account. You
  see it in 3D: drag to turn it, click to see all of it. Games that know Miis show them, with shapes that are our own, so a Mii looks a bit
  different than on the console. Homebrew like MiiPort can import and export them.
  <br><img src="docs/media/miis.png" alt="The Mii creator, with four Miis and the parts of one" width="85%">
- **At the top right:** Renegade's page on GitHub, who plays, and full screen.
- **Settings:** accounts and game folders, and below them
  - **Graphics:** WebGPU renderer, graphics card, 3D resolution, upscaling with AMD FSR, sharpness, textures, colors, vertical sync
  - **Playing:** volume, frame generation, what slow games do, speed display, vibration, mouse as a finger
  - **Console:** language, region, fast forward, and what happens while you use another window
  - **Renegade:** animations, and how much the terminal tells

A game without a cover gets one made from its name. To give it a real one, put `cover.jpg` into its folder, or a `.jpg` with
the same name next to its file.

## The menu in games

**Esc** pauses the game, which then needs no CPU at all. From there you can go on, save the moment or go back to it, save a
picture, change to full screen, restart, change settings and controls, or go back to the library. All of it works with a gamepad, too.

### Saved moments

**F5** saves everything as it is right now, and **F9** goes back to it. In Pokémon Violet's open world saving takes less than a
second, and going back is hardly noticeable. There is one moment at a time, it needs as much memory as the game uses, and it is
gone when the game closes. Your save files on the disk are not part of it, so keep saving in the game as well.

### 3D resolution and upscaling

These are in the launcher's settings, under *Graphics*.

**100 %** is what the console draws. More looks sharper and needs a faster GPU, less helps a slow one. It counts at once, without a
restart. Shadows and small helper pictures keep their size, as games count their pixels.

| Upscaling | What it does |
| --- | --- |
| **Smooth** | The usual way, a little soft |
| **Sharp** | Finds edges and keeps them sharp |
| **AMD FSR** | FidelityFX Super Resolution 1.0, with a sharpness that you choose. Works on every card |
| **Pixels** | Every pixel stays a square, for games made of pixels |

For AMD FSR, these resolutions are the ones that AMD recommends: 77 % (ultra quality), 67 % (quality), 59 % (balanced) and
50 % (performance).

### Frame generation

| Method | What it does |
| --- | --- |
| **Off** | Shows the pictures of the game |
| **Mix** | Blends two pictures. Costs almost nothing, but motion looks soft |
| **Motion** | Finds out where everything moves, and puts it on its way there |
| **Fine motion** | The same with four times as many places to look at |
| **RIFE** | A neural network that draws what is between two pictures. Looks natural, and needs a fast GPU |
| **Lossless** | Runs the frame generation of Lossless Scaling, if you own it. Choose your own `Lossless.dll` in the settings. It is not part of Renegade |

**x2** to **x8** says how many pictures are shown for each one of the game, up to what your screen can do. The
methods that follow motion are Renegade's own, and work on every card. The game itself does not get faster, and buttons react up
to one picture later. At very few pictures a second there is little that it can do.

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
| `--api <name>` | What WebGPU runs on: `auto`, `vulkan`, `dx12`, `metal` or `opengl` |
| `--volume <0 to 100>` | How loud it is |
| `--resolution <n>` | How many times more pixels in each direction, as in `2` or `1.5` |
| `--docked` | As if the console was in its dock, where games draw at 1080p |
| `--players <1 to 8>` | How many people play here |
| `--behind <slow\|auto\|lag>` | What games do that are too slow: slow down, or leave pictures out |
| `--fullscreen` | Start without a window frame |
| `--log <quiet\|normal\|all>` | How much to tell in the terminal |
| `--log-file <file.txt>` | Also write the log to this file |
| `--sound <file.wav>` | Save the sound instead of playing it |
| `--screenshot <file.png>` | Run for some seconds without a window, and save the last picture |
| `--seconds <n>` | How long that is, 5 by default |
| `--press <button>@<n>` | Press a button after n seconds of such a run, as in `A@2.5`. Can be repeated |
| `--speed <percent>[@n]` | Let time go faster or slower in such a run, maybe only after n seconds |
| `--state <save\|load>@<n>` | Save the moment after n seconds of such a run, or go back to it |

Options only count for that run, and do not change your settings.

With the environment variable `RENEGADE_COUNTS` set, the log tells every second what happens how often, which thread is how busy, and
which line of the source waited. That helps to find out why something is slow.

## Where your data is

| | Windows |
| --- | --- |
| Everything | `%APPDATA%\Renegade` |
| Saves | `saves\<program id>` |
| Copies of saves from before the last starts of a game | `backups\<program id>` |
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
    K --> V[renegadevideo<br>films, own thread]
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

Measured on the development computer (GeForce GTX 1660), with versions 0.4.0 to 1.0.3:

| | Speed |
| --- | --- |
| Pokémon Violet, village of Cabo Poco | 30 FPS, which is the game's limit. About 38 without it |
| Pokémon Violet, open world near the start, 1,850 draws a frame | 28 to 30 FPS, with little room for more. Less for moments when something new appears |
| Pokémon Violet, the same with DirectX 12 | 30 FPS in the village, 25 to 29 in the open world |
| Super Mario Odyssey, walking through the Cap Kingdom | 48 FPS in the open field, up to 59 elsewhere. The Switch has 60 |
| New Super Mario Bros. U Deluxe, story and first level | 60 FPS |
| Pokémon Violet, bedroom, 366 draws a frame | about 40 FPS, about 33 at 2x resolution. The Switch has 30 |
| Super Mario Bros. Wonder, first level | 60 FPS, with short stops while it loads |
| Pokémon Violet, films | 45 to 50 FPS |
| Pokémon Violet, story, with up to 900 draws a frame | 8 to 36 FPS |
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

[![Build](https://github.com/TS-DEV-DEBUG-V2/Renegade/actions/workflows/build.yml/badge.svg)](https://github.com/TS-DEV-DEBUG-V2/Renegade/actions/workflows/build.yml)
[![Release build](https://github.com/TS-DEV-DEBUG-V2/Renegade/actions/workflows/release.yml/badge.svg)](https://github.com/TS-DEV-DEBUG-V2/Renegade/actions/workflows/release.yml)
[![Rust](https://badgen.net/badge/Rust/1.95/orange)](https://www.rust-lang.org)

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

[![Top language](https://img.shields.io/github/languages/top/TS-DEV-DEBUG-V2/Renegade?style=flat&color=ce422b&logo=rust&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/)
[![Code size](https://img.shields.io/github/languages/code-size/TS-DEV-DEBUG-V2/Renegade?style=flat&color=673ab7&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/)

| Path | Contents |
| --- | --- |
| [`crates/renegade`](crates/renegade) | The program: launcher, window, menus, input, sound and settings |
| [`crates/renegadecpu`](crates/renegadecpu) | Guest memory, decoding of ARM64 and 32-bit code, interpreter and JIT |
| [`crates/renegadekernel`](crates/renegadekernel) | The Horizon kernel and all services |
| [`crates/renegademaxwell`](crates/renegademaxwell) | GPU command lists, engines, memory layouts and shaders |
| [`crates/renegaderender`](crates/renegaderender) | WebGPU drawing, and showing pictures |
| [`crates/renegadevideo`](crates/renegadevideo) | Films: the console's decoder and converter |
| [`crates/renegadeloader`](crates/renegadeloader) | NRO, NSO, NSP, XCI, NCA, NPDM and RomFS |
| [`crates/renegadelog`](crates/renegadelog) | The log in the terminal |
| [`vendor`](vendor) | Libraries of others with small changes, each with a `RENEGADE.md` that lists them |
| [`docs`](docs) | Documentation and pictures |
| [`tools`](tools) | Helpers for working on Renegade |

## Tests

```powershell
cargo test --workspace --profile quick
```

More than 300 tests cover the CPU, kernel, loaders, GPU engines, shaders, films and menus. The JIT runs the same guest programs as the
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
- [x] First large commercial 3D game: Pokémon Violet
- [x] Internal resolution and frame generation
- [x] Films for the console's video chip
- [x] Super Mario Bros. Wonder in its first level
- [x] DirectX 12 as a second choice for all graphics
- [ ] Balatro from start to end
- [x] Vector registers kept in host registers
- [x] Programs with 32-bit code
- [x] Super Mario Odyssey in its first kingdom
- [x] First commercial game with 32-bit code: New Super Mario Bros. U Deluxe
- [x] Mii creator
- [ ] Super Mario Odyssey at 60 FPS
- [ ] Linux
- [ ] Super Mario Bros. Wonder from start to end
- [ ] ARM64 hosts, running guest code natively (NCE)
- [ ] Pokémon Violet from start to end

No dates, as this is a hobby. [ROADMAP.md](ROADMAP.md) has the long version, [CHANGELOG.md](CHANGELOG.md) what has changed.

## Known problems

[![Issues](https://img.shields.io/github/issues/TS-DEV-DEBUG-V2/Renegade?style=flat&color=ff5722&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/issues)
[![Closed issues](https://img.shields.io/github/issues-closed/TS-DEV-DEBUG-V2/Renegade?style=flat&color=4caf50&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/issues?q=is%3Aclosed)

- Most commercial games do not start, as parts of the GPU and some services are missing.
- Films for the console's video chip are checked with test films, but no game that uses them was tried yet. Pokémon Violet decodes
  its films itself. MPEG-2, VC-1 and JPEG pictures for
  the video chip are not there.
- **Renegade 1.0.0** can make the graphics driver restart with early saves of Pokémon Violet, and the game stands still then. That is
  fixed since 1.0.1.
- Only one game with 32-bit code was tried, and only its beginning.
- Miis in games were only tried with New Super Mario Bros. U Deluxe. A real console refuses a whole Mii database exported from Renegade, as
  it has no signature. Single Miis have none anyway.
- Pokémon Violet sometimes ran slower from its start on in 1.0.1. It did not happen in 14 starts with 1.0.2, but the reason was never
  found. If you see it, starting again helps.
- Pokémon Violet gets slower where many people stand together, and stutters when it sees something for the first time.
- With DirectX 12, the very first start of a large game takes about a minute, as its shaders are compiled. Later ones take seconds.
  Keep `dxcompiler.dll`
  and `dxil.dll` from the ZIP next to `renegade.exe`: the older compiler of Windows gives up on some large shaders, and those things
  are missing then.
- Saved moments are gone when the game closes.
- Updates, add-ons, tessellation and most sound effects were only checked with small tests, not with a commercial game.
- The first seconds of a game can stutter while pipelines are built.
- hbmenu, and others that draw with the CPU, are slow.
- Clocks of the guest are in UTC.
- Touch, gamepads, rumble and motion have been tried on little hardware.
- Keeping the compiled code of a large game takes 100 to 140 MB.

## Troubleshooting

**The window stays black, or there is no usable GPU.** Update the driver of your graphics card. Renegade needs Vulkan or Direct3D 12.

**A game does not start.** Look at the red and yellow lines in the terminal, or in `%APPDATA%\Renegade\last-run.txt`.

**It says that a file is encrypted.** Then it is, and Renegade cannot open it.

**It is slow.** Set *3D resolution* to 67 % and *Upscaling* to AMD FSR, and *Terminal* in the settings to *Normal*, as *All* costs speed. Plug in the charger of a laptop.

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
Nobody knows. Balatro came first because it is small, and Pokémon Violet took a lot of work on the GPU, which now helps others.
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

[![PRs](https://img.shields.io/badge/PRs-welcome-2ea44f?style=flat&logo=git&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/pulls)
[![Pull requests](https://img.shields.io/github/issues-pr/TS-DEV-DEBUG-V2/Renegade?style=flat&color=2196f3&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/pulls)
[![Forks](https://img.shields.io/github/forks/TS-DEV-DEBUG-V2/Renegade?style=flat&color=ff9800&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/forks)
[![Contributors](https://img.shields.io/github/contributors/TS-DEV-DEBUG-V2/Renegade?style=flat&color=e91e63&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/graphs/contributors)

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
Pokémon Violet and Pokémon Legends: Z-A are by Game Freak and published by Nintendo and The Pokémon Company.

Renegade contains no copyrighted material of Nintendo. It is made for homebrew, and for playing games that you own. What you
may do with your own games depends on where you live, and is your responsibility.

## License

[![License](https://badgen.net/github/license/TS-DEV-DEBUG-V2/Renegade?color=red)](LICENSE)
[![GNU](https://img.shields.io/badge/GNU-free_software-a42e2b?style=flat&logo=gnu&logoColor=white)](https://www.gnu.org/licenses/agpl-3.0.html)
![open source](https://img.shields.io/badge/open_source-yes-3da639?style=flat&logo=opensourceinitiative&logoColor=white)

<a href="LICENSE"><img src="https://www.gnu.org/graphics/agplv3-with-text-162x68.png" alt="GNU AGPLv3: Free as in Freedom" width="162"></a>

© 2026 TS-DEV-DEBUG-V2

Renegade is free software under the [GNU Affero General Public License, version 3](LICENSE). You may use, study, change and
share it. If you share a changed version, also over a network, you have to share its source code under the same license.
There is no warranty.

The libraries inside have their own licenses, listed in [THIRD-PARTY.md](THIRD-PARTY.md).

## Credits

- **TS-DEV-DEBUG-V2**, who makes Renegade
- **[Switchbrew](https://switchbrew.org)**, whose documentation of Horizon OS makes projects like this possible
- **[SwitchRecomp by MZ Labs](https://github.com/Dekopon-dev/SwitchRECOMP-Tool/)**, whose runtime was studied
- **[AMD FidelityFX FSR 1](https://github.com/GPUOpen-Effects/FidelityFX-FSR)** and **[RIFE](https://github.com/hzwer/ECCV2022-RIFE)**, for making pictures
  larger and more
- **NVIDIA** and **[Mesa](https://mesa3d.org)**, for open documentation of the GPU
- **[Mata Network](https://github.com/remade-with-rust)**, for decoders of H.264, H.265 and VP9 in Rust, and the makers of
  **[vp8-decoder](https://crates.io/crates/vp8-decoder)**
- **[wgpu](https://github.com/gfx-rs/wgpu)**, **[egui](https://github.com/emilk/egui)**,
  **[winit](https://github.com/rust-windowing/winit)** and **[gilrs](https://gitlab.com/gilrs-project/gilrs)**
- Everyone who writes homebrew. Without it there would be nothing to test with

Written with the help of Claude. The full list is in [CREDITS.md](CREDITS.md).

## Activity

[![Last commit](https://img.shields.io/github/last-commit/TS-DEV-DEBUG-V2/Renegade?style=flat&color=00bcd4&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/commits/main)
[![Commits a month](https://img.shields.io/github/commit-activity/m/TS-DEV-DEBUG-V2/Renegade?style=flat&color=8bc34a&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/graphs/commit-activity)
[![Commits](https://badgen.net/github/commits/TS-DEV-DEBUG-V2/Renegade?color=purple&icon=github)](https://github.com/TS-DEV-DEBUG-V2/Renegade/commits/main)
[![Watchers](https://img.shields.io/github/watchers/TS-DEV-DEBUG-V2/Renegade?style=flat&color=795548&logo=github&logoColor=white)](https://github.com/TS-DEV-DEBUG-V2/Renegade/watchers)
[![website](https://img.shields.io/badge/website-online-ff2e45?style=flat&logo=githubpages&logoColor=white)](https://ts-dev-debug-v2.github.io/Renegade/)

[![Contributors](https://contrib.rocks/image?repo=TS-DEV-DEBUG-V2/Renegade)](https://github.com/TS-DEV-DEBUG-V2/Renegade/graphs/contributors)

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

## Since you've come this far you deserve a joke or 2 !

<div>
  <img src="docs/media/compiling.png" width="300" align="left">
  <img src="docs/media/dep_scaled.png" width="300" align="right">
  <br clear="all">
</div>

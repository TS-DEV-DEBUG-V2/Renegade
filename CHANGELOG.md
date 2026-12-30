# Changelog

## 0.4.0 - 2026-12-30

Pokémon Violet runs: title, character, story, films, and walking around at home.

### Added

- **Internal resolution** from 0.5x to 6x, in the settings and in the menu over a game. It counts at once
- **Frame generation**: mixing, following motion, and following it finely, with 2 to 8 pictures for each one of the game
- Menus can be used with the left stick, and go on while a direction is held. On gamepads that are not Nintendo's, the printed
  A and B count in menus
- A place to try out vibration and motion on the Controls page
- The log tells which module of the source a line is from
- `--resolution`, `--cores`
- Game updates: `game.update.nsp` next to a game, or a folder `update` inside of its folder
- Add-ons (DLC): `game.dlc.nsp`, or a folder `dlc`
- The threads of a program run on up to four threads of this computer at once. `--cores` says how many
- Shaders: tessellation, programs with two vertex shaders, and floats of 64 bits
- The GPU counts what could really be seen, without waiting for it
- Sound: splitters, effects (echo, halls, filters, limiters, compressors, and sound that programs change themselves), and
  lists that only have the mixes that changed, without which later games would be silent
- Lists of saves, and devices for films. Films for the video chip are not decoded yet and stay dark
- A button for Renegade's page on GitHub in the launcher

### Faster

- Vulkan is used where there is one
- Threads of the emulator are placed on cores by what they do
- Draws that belong together are merged, and vertices, constants and texture descriptions are kept while nothing changes them
- Memory that the GPU uses is watched with a map of pages instead of a list

### Fixed

- People, tables and other things of large games that were invisible, as their vertices come from storage buffers
- A black disc instead of the sun, and light that slid to the left with every blur
- Textures that were too blurry, as their choice of a smaller size was not followed
- Sound that was cut and pictures that stuttered in films, as the console waited for files
- The English entry in Violet's list of languages, and names typed on the keyboard
- Results of compute programs reach the CPU before it is told that the work is done
- Draws wait for results of compute programs only if they read them, and for all of them at once

## 0.3.0 - 2026-12-30

### Added

- SuperTuxKart runs: menus and races in 3D, at about 30 frames per second
- Accounts: several people with a name, a picture and saves of their own. The first one is called Renegade
- Rumble, with a slider for its strength, and motion controls: the right mouse button, two keys, or the sensors of a
  DualShock 4 or DualSense on a cable
- A keyboard on the screen when a game asks for text, for keys, gamepads and touch
- Shaders and compiled game code are kept on disk, with a counter while they load
- Pipelines are built in the background
- GPU: compute programs, storage buffers, images, geometry programs, layered targets, targets of different sizes,
  instances drawn together, counters, and draws that depend on them
- Shaders: jumps by a table, small floats, small constants, predicates and flags as numbers, texture levels, votes, and
  gathers with four offsets
- Services: Opus sound, encrypted connections that can be set up, nearby play, figures, infrared, albums, word checks,
  alarms, Bluetooth, volume, and more. Nobody is there to answer on most of them
- System calls that programs rarely make, and waiting for numbers of 64 bits
- A log with a look of its own

### Faster

- Compiled code follows jumps in longer traces, and loops keep guest registers in host registers
- Files are read ahead, and listings of folders are remembered
- Vertices of common formats are unpacked directly
- Waiting threads sleep instead of spinning

### Changed

- The launcher has larger, deeper buttons that move when they are pointed at and pressed
- Renegade's window goes away at once when it is closed

### Fixed

- Vertex shaders that the older compiler of DirectX refused because of an absolute value
- A crash of the host's graphics library when a race of SuperTuxKart began

## 0.2.0 - 2026-12-29

The first public release. Windows only, because of development.

### Added

- Balatro starts, plays its intro and reaches its main menu
- One program with a launcher: library with covers and time played, controls, settings, start animation
- Menu over a running game, speed display, screenshots, full screen
- Gamepads, touchscreens, and the mouse as a finger. All keys and buttons can be chosen
- Guest graphics on a thread of their own, shown without leaving the GPU
- 2D engine, condition codes, comparisons and more in the shader translator
- Services that retail games ask for: accounts, add-ons, parental control, play reports and others
- NSP, XCI, NCA and game folders, if they are already decrypted
- Write watches, so that unchanged textures are not read again
- Saves and settings in the user's data folder. Those of earlier versions are copied there
- The log of the last run in a file, and crashes in the log

### Fixed

- Resizing the window could end the program
- Shaders with 32 or more inputs were refused by the host
- Pictures could be upside down

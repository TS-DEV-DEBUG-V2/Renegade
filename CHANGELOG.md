# Changelog

## 1.0.5 - 2027-01-02

The opening at Lumiose Station in **Pokémon Legends: Z-A** is playable. In 1.0.4 the player's bag appeared on its
own. The player is now visible while walking and talking to passengers.

### Fixed

- Restored missing station walls, arches, lamps and benches in Pokémon Legends: Z-A. The GPU now uses the correct
  starting instance for indirect draws. Integer shader instructions keep their condition flags even when the
  destination is the zero register.
- Renegade now draws the rest of a model when a shader asks for a cube map and the game supplies a 2D texture.
  The shader reads zero from that binding. Real cube maps still use all six faces.

### Performance

- Draws with a single step now pass their buffers straight to the renderer. This avoids copying texture lists,
  shader settings and other data for each draw.
- Empty texture slots skip the sampler lookup. Missing cube maps share one small texture.

## 1.0.4 - 2027-01-01

Miis in games, and in 3D in the launcher

### Added

- **Games show Miis:** heads, hair, noses, glasses and painted faces, with shapes and textures that Renegade makes itself. Nothing of
  them comes from the console. Tried with New Super Mario Bros. U Deluxe
- **The Mii creator shows your Mii in 3D.** Drag to turn it, and click to see all of it
- Homebrew can import and export Miis, as MiiPort does, and the launcher keeps what it changed

### Fixed

- Many Miis were refused by games, as their numbers did not look like those of a console
- Transparency that a game sets on its own is no longer ignored. Parts that are painted onto each other could become black

## 1.0.3 - 2027-01-01

A hotfix for things that were not there

### Fixed

- Question blocks in New Super Mario Bros. U Deluxe vanished when they were hit. They turn brown now, as they should. The game loads a
  sheet of tiles and then draws the moving ones on it, but Renegade started with an empty sheet. Everything that is drawn on now starts
  with what the game loaded there, in all games
- The coin counters in Super Mario Odyssey could turn into striped squares, or other things that a game draws only once could be
  missing, when the computer was busy. Renegade then leaves out pictures to keep the full speed, and took such things for
  something that comes again in the next picture, as games use the same memory for both

## 1.0.2 - 2027-01-01

New Super Mario Bros. U Deluxe, a Mii creator, smoother Super Mario Odyssey, and games that keep their full speed

### Added

- **Mii creator** in the launcher: faces, hair, eyes, glasses and more, all drawn by Renegade itself. A Mii can be the picture of your
  account. Games can read names and looks, but do not show the faces, as the graphics for that belong to Nintendo
- **New Super Mario Bros. U Deluxe** starts and shows its story at 60 FPS, the first commercial game here with 32-bit code
- The mouse works as a finger on web pages, and gamepads work in them without a click first

### Faster

- Super Mario Odyssey no longer waits for the graphics card several times a picture where it only reads a few numbers

### Fixed

- Games keep their full speed when pictures take too long: fewer pictures, but no slow motion
- Web pages fill the window in white from the start, and no longer cover the speed display and the notices
- Programs of the graphics card, vertices and constants from an earlier scene were used again when a game put other memory at the
  same place. Things were black or missing then
- 32-bit code: loads that change their own offset register, and the calls that clean the cache

## 1.0.1 - 2027-01-01

Super Mario Odyssey, the screens of the console, more speed, and no more restarts of the graphics driver in Pokémon Violet

### Added

- **Super Mario Odyssey** starts, and can be played in its first kingdom. Folders with an unpacked package show up as one game,
  with its name, version and icon
- **Programs with 32-bit code**: ARM and Thumb instructions, for the interpreter and the JIT. Only tried with programs of our own so far
- **Web pages** that games open, such as manuals. The browser that is part of Windows shows them, and gamepads work in them
- **Who plays?** When a game asks for an account, you can choose one. Error messages and the screen for controllers are real, too
- **Notices** in the corner: who plays, saved pictures, and gamepads that come and go
- **TV mode**: games draw as if the console was in its dock. `--docked` on the command line
- **Up to eight players**, each with a gamepad of their own. `--players` on the command line
- ETC2 and EAC textures, and small packed formats
- `--speed` lets time go faster or slower in runs without a window, and `RENEGADE_COUNTS` tells what happens how often

### Faster

- Finished shaders are kept, so that later starts of a game take about half as long
- The village of Cabo Poco in Pokémon Violet holds its 30 FPS, and would reach about 38 without that limit. With DirectX 12 it gets
  30, too. The open world has 28 to 30
- Super Mario Bros. Wonder stays at 60 FPS in its first level
- Compiled code keeps vector registers in those of the host, and knows many more instructions
- Memory is looked at once for each list of commands, and nobody waits to find out whether a game looks at a result

### Fixed

- **Early saves of Pokémon Violet made the graphics driver start anew**, and the game stood still. Renegade let the graphics card wait
  for counts that never came. Nothing waits for them now
- Shaders with a loop that never ends cannot stop the graphics card any more
- The first voice of a game could be silent, as in the title of Super Mario Odyssey
- Sound in films had holes when a picture was late
- The debug views showed nothing in most games

## 1.0.0 - 2026-12-31

The first full release: films for the video chip, DirectX 12 next to Vulkan, and all that Pokémon Violet's islands were missing

### Added

- **Films for the console's video chip**: H.264, H.265 with 8 and 10 bits, VP9 and VP8, and the converter that gives them their colors
- **A website** with the download, guides, and a list of what runs that everybody can add to
- **Favorites**, which come first in the library, and a page that tells how much room prepared shaders and code take, and clears them
- **Tell others how it runs**: the options of a game open a form on GitHub that has the game and your computer in it already
- **Updates, add-ons and mods** can be added, turned on and turned off in the options of a game. Mods can be ZIP files
- **Saves** can be brought from Ryujinx, Yuzu, Eden and similar emulators, from folders and from ZIP files, and exported
- **Settings for one game**, which count instead of the usual ones
- **Debug views**: boxes around everything that is drawn, wires, how often each pixel is drawn, and a color for each draw
- Microsoft's shader compiler for DirectX 12 comes with Renegade, so that large shaders work on every computer

### Faster

- The village of Cabo Poco in Pokémon Violet, with about 1,400 draws, went from 20 to 28 FPS with Vulkan and from 10 to 25 with
  DirectX 12: far fewer submissions to the driver, bind groups that fit again in the next picture, and nobody waits for the end
  of a picture any more
- Super Mario Bros. Wonder has far fewer stutters, as large textures are unpacked by several threads
- New shaders are compiled in the background while the game goes on, and those that a picture waits for come first
- Shaders that were seen once are kept when Renegade gets updated, in every game
- With DirectX 12, compiled shaders are kept, too. The second start of Pokémon Violet takes 3 seconds for them instead of 48

### Fixed

- With DirectX 12, people in Pokémon Violet had green hair, white skin and dark clothes, as stencils were read as empty
- Renegade could hang instead of closing
- Renegade could crash when graphics drivers were unloaded while they were still at work
- Pokémon Violet's palms, hedges, fences and many trees were missing
- Super Mario Bros. Wonder turned dark after some steps, as new textures were mistaken for old pictures in the same memory

## 0.5.0 - 2026-12-31

The open world of Pokémon Violet at 25 to 30 FPS, close to the 30 of the console

### Added

- **Saved moments**: F5 keeps the whole game as it is, and F9 goes back to it, until the game closes
- **AMD FidelityFX Super Resolution 1.0** with a sharpness to choose, and upscaling by Renegade's own edge filter or with whole
  pixels
- **3D resolution** in percent, from 33 to 600, with the steps that AMD recommends
- **WebGPU renderer**: Vulkan, DirectX 12 or what else there is, and which graphics card. `--api` on the command line
- **Frame generation with RIFE**, a neural network, and with Lossless Scaling for those who own it and choose their own
  `Lossless.dll`
- Settings for texture sharpness, brightness, contrast, saturation, vertical sync, filling the window, language and region, and
  for what happens in the background
- Fast forward while Tab is held
- Copies of saves, made before a game starts
- Cheats, and mods that replace files or change code
- A new library, where one game is in the middle and lights up the background
- The pause menu works with a gamepad, and tells when shaders are compiled
- Games that are too slow can leave pictures out instead of slowing down
- The screen stays on while a game runs
- Services: filtering of words, what is attached to controllers, and copies of saves on servers
- Shaders: checks before divisions, and instructions for caches

### Faster

- Pokémon Violet's open world went from 9 to between 25 and 30 FPS on the same computer
- Shaders with many memory accesses compile up to nine times faster, as each access only looks into the buffer that it can
  reach. The finished pipelines of the driver are kept on disk, so the second start of a game has hundreds of them in under a
  second
- Several shaders are compiled at once
- Compiled code for sums, largest and smallest of pairs of floats, steps towards 1/x and 1/√x, rounded products, swapped bytes
  and pairs that are loaded exclusively, which the interpreter did before
- Drawing goes on while results of compute programs are on their way, and results that nobody reads stay on the GPU
- The GPU's commands are read on one thread and done on another
- The frame generation methods *Motion* and *Fine motion* need about a tenth less time
- Finding room for GPU memory no longer takes longer the more a game has

### More accurate

- *Motion* and *Fine motion* ask places that are further away how things move. Compared with real pictures of Pokémon Violet,
  there are 9 to 30 % fewer wrong pixels, depending on the scene. Sudden turns can still break into small pieces

### Known problems

- Pokémon Violet hides the player after a save in the open world is loaded, until A is pressed when a white "!" pops up

### Fixed

- Balatro crashed after going back to a saved moment, as the sound was not taken back too
- Ground, stairs and walls in the open world that were missing or black
- A rare crash while waiting, when Windows took a processor away at the wrong moment
- Threads of the same priority no longer interrupt each other, as on the console
- Things that flickered where the same surface is drawn twice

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

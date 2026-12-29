# Changelog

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

# Troubleshooting

Look at the terminal first. Yellow lines are warnings, red ones are errors. The same is in `%APPDATA%\Renegade\last-run.txt`
until the next start. *Terminal: All* in the settings tells more, and makes games slower.

| Problem | What helps |
| --- | --- |
| Windows warns about an unknown publisher | The program is not signed. *More info*, then *Run anyway*, if you downloaded it from the [releases](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases) |
| "There is no usable GPU" | Update the graphics driver. Vulkan or Direct3D 12 is needed |
| The library is empty | Add the folder that contains the games in the settings. Renegade looks five folders deep |
| "Still encrypted" | Renegade cannot open that file |
| "has no romfs" | The folder of the game needs `romfs/` or `romfs.bin` next to `exefs/` |
| The game stops, and the launcher comes back | Please report it, with the log |
| Parts of the picture are missing | Lines such as "Cannot draw something" tell why. Please report them |
| Gamepad does nothing | The Controls page shows what arrives. Try another USB port, or without other mapping software |
| The mouse presses things in a game | Switch off *Mouse as a finger* |
| No sound | Check the volume in the menu, and that Windows has an output |
| It is slow | Set *3D resolution* to 67 % and *Upscaling* to AMD FSR in the settings, and *Terminal* to *Normal* |
| Moving things have odd edges | Try another method of frame generation, or *Off* |
| The player is invisible in Pokémon Violet after loading a save outside | A known problem without a cure yet. Walk on, and press A when a white "!" pops up |
| Stutter at the start | Pipelines are being built. It gets better after some seconds |
| Things are missing with DirectX 12 | Set *WebGPU renderer* to Vulkan. The shader compiler of Windows gives up on some large shaders |
| A save is broken | Copies from before the last starts are in `%APPDATA%\Renegade\backups\<program id>` |
| Settings are broken | Delete `%APPDATA%\Renegade\settings.json`. Saves are not in it |

To rule out the JIT, start with `renegade --interpreter <game>`. It is very slow, but if the problem is gone, it is one of the
JIT, which is good to know in a report.

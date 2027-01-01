# Questions and answers

**Do I need firmware, `prod.keys` or `title.keys`?**
No. Renegade has no use for them and never reads them.

**Where do I get games?**
From your own console. Please do not ask for links, such issues are closed.

**Why does it say that my game is encrypted?**
Because it is. Renegade only opens content that is already decrypted, and does not help with decrypting.

**Is emulation legal?**
Writing and using an emulator generally is, but laws differ, above all about copying your own games. We are not lawyers.

**Why only Windows?**
Because of development: one system is easier while everything changes daily. Linux comes next. Memory, JIT and input
already have code for it, sound does not.

**Why not Windows on ARM, or Android?**
The JIT makes x86-64 code. On ARM64 the plan is to run guest code natively, but that is not written yet.

**Why WebGPU?**
One API for Direct3D 12, Vulkan, Metal and browsers. On Windows, Renegade uses it on top of Vulkan, or Direct3D 12 where
there is no Vulkan. *WebGPU renderer* in the settings chooses the other one.

**Is there DLSS?**
No. WebGPU has no way to use it. AMD FSR 1.0 works on every card, including those of NVIDIA.

**Can saved moments be kept after closing the game?**
Not yet. Use the saves of the game for that.

**Why does Renegade use so little of my CPU?**
The threads of a program run on up to four threads of your computer, and the graphics on more. Many programs still do nearly
everything on one thread, and then the others have nothing to do.

**Why does my antivirus not like it?**
The program is new, not signed, and writes code into memory while it runs, as every JIT does. The source is here, and you can
build it yourself.

**Can I use my saves of another emulator?**
Yes. The options of a game in the library (**F10** or **+**) list the saves that Ryujinx, Yuzu, Eden and similar emulators have for
it, and also take folders and ZIP files. The save that was there before is copied first, so you can go back.

**Do games with 32-bit code run?**
New Super Mario Bros. U Deluxe does, as far as it was tried. Please tell how yours goes.

**Why do games not show my Mii?**
The Mii creator of Renegade is our own, and so are its drawings. Games get the name and a number for each part, but they draw faces with
graphics that belong to Nintendo. Those are not included, as Renegade has nothing of Nintendo's in it.

**How do several people play?**
Connect a gamepad for each, and choose the number of players in the settings. If there is one gamepad too few, the first player has the
keyboard.

**Nothing happens when a game opens a web page?**
Renegade needs Microsoft Edge WebView2 for that. Windows 11 always has it, and Windows 10 usually.

**Are there online functions?**
Homebrew can use sockets if you turn the network on. Nintendo's online services are not supported.

**Updates and DLC?**
Yes, in the options of a game in the library (**F10** or **+**), or next to the game, see the [README](../README.md#updates-and-add-ons). Mods and cheats work, too, see
[there](../README.md#mods-and-cheats).

**Is the frame generation an AI?**
RIFE is a neural network, and is built in. *Motion* and *Fine motion* are optical flow: Renegade looks where everything moves
between two pictures, and draws what is in between.

**Can Renegade use Lossless.dll?**
Yes, if you own Lossless Scaling. Choose *Lossless* as frame generation, and show Renegade your own file. It is not part of
Renegade, as it belongs to a program that costs money, so please do not ask for it.

**Can Pokémon Violet run at 60 FPS?**
The game itself limits itself to 30 on the console, and where Renegade is fast enough it already shows more. Frame generation
makes it look smoother.

**Why the name?**
It is "rebelling" against Nintendo, in quotes, as it is legal.

**Is this related to yuzu, Ryujinx, or others?**
No. The code is new. See the [credits](../CREDITS.md).

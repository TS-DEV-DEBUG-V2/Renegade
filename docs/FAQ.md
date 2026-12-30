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
there is no Vulkan. `WGPU_BACKEND=dx12` chooses the other one.

**Why does Renegade use so little of my CPU?**
The threads of a program run on up to four threads of your computer, and the graphics on more. Many programs still do nearly
everything on one thread, and then the others have nothing to do.

**Why does my antivirus not like it?**
The program is new, not signed, and writes code into memory while it runs, as every JIT does. The source is here, and you can
build it yourself.

**Can I use my saves of another emulator?**
There is no import. Saves are plain files in `%APPDATA%\Renegade\saves\<program id>`, so copying may work. Make a backup.

**Are there online functions?**
Homebrew can use sockets if you turn the network on. Nintendo's online services are not supported.

**Updates and DLC?**
Yes, next to the game, see the [README](../README.md#updates-and-add-ons). There are no mods or cheats yet.

**Is the frame generation an AI?**
No neural network is in it. It is optical flow: Renegade looks where everything moves between two pictures, and draws what is in
between.

**Can Renegade use Lossless.dll?**
No. That file belongs to another program that costs money, so it is not here. You can run Lossless Scaling itself on
Renegade's window. Switch off one of the two frame generations then.

**Can Pokémon Violet run at 60 FPS?**
The game itself limits itself to 30 on the console, and where Renegade is fast enough it already shows more. Frame generation
makes it look smoother.

**Why the name?**
It is "rebelling" against Nintendo, in quotes, as it is legal.

**Is this related to yuzu, Ryujinx, or others?**
No. The code is new. See the [credits](../CREDITS.md).

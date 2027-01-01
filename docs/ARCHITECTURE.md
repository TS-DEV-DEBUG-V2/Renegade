# Architecture

How Renegade is put together, and why. Paths are relative to `crates/`.

```mermaid
flowchart TB
    subgraph window thread
      app[app.rs: events, window] --> ui[ui: launcher and menu]
      app --> present[Presenter]
    end
    subgraph console thread
      launch[launch.rs] --> kernel[renegadekernel]
      kernel --> cpu[renegadecpu]
      kernel --> maxwell[renegademaxwell]
    end
    subgraph renderer thread
      render[GpuRenderer]
    end
    maxwell -- draws, uploads --> render
    render -- finished picture --> present
    app -- buttons, touches --> kernel
```

## Threads

| Thread | Work |
| --- | --- |
| Window | Events, launcher, menu, showing pictures. Sleeps when nothing changes |
| `console` and `core 1` to `core 3` | Everything of the guest: CPU, kernel, services, sound mixing |
| `commands` | Reads the lists of commands that the guest gives the GPU |
| `gpu` | Does what they say, and describes the draws |
| `renderer` | Turns draws into WebGPU work |
| `gamepads` | Waits for gamepads |

The guest can be one picture ahead of the renderer, and the renderer one ahead of the GPU. More would be faster on paper, but
games would feel slow to react.

## CPU: `renegadecpu`

- **`mem.rs`** The guest's address space of 39 bits, in pages of 4 KiB with their permissions. Where the host allows it, guest
  memory also appears in a window at its guest addresses, so compiled code reaches it without a page table walk. Pages can be
  *watched*: they are write-protected on the host, and the first write tells that a texture has to be read again.
- **`decode.rs`** Turns ARM64 into a form that the interpreter and the JIT share.
- **`interp.rs`** The interpreter. It defines what is right.
- **`jit/`** Compiles one block at a time into an arena of executable memory. `emit.rs` has the common instructions,
  `vector.rs` floating point and vectors, `asm.rs` a small assembler. What has no fast path calls the interpreter for that
  instruction. `warm.rs` keeps vector registers in those of the host between instructions, and writes each change to memory at once,
  so that a fault or a call finds them there. `fault.rs` catches host faults of memory accesses and goes on at a slow path.

- **`arm32/`** Programs with 32-bit code. Each ARM or Thumb instruction becomes some of the 64-bit ones, so the interpreter and the
  JIT run them without knowing. Conditions and the two kinds of code are part of the address that a block has inside Renegade.

`tools/assemble32.sh` makes the test programs for it.

## Kernel: `renegadekernel`

One process with its threads. Supervisor calls are in `svc.rs`, waiting and waking in `sync.rs`. `cores.rs` has up to
four host threads, each of which stands for a core of the console and runs whichever guest thread is next. Everything in the
kernel is behind one lock, which is released while guest code runs. The GPU works on a thread of its own, in
`services/gpu.rs`, and wakes the kernel through `alarm.rs`. With `--cores 1` only one guest thread runs at a time, which helps
to tell whether a problem comes from several of them.

`turn.rs` says who is next among threads that are equally important. As on the console, they do not interrupt each other: one
goes on until it waits or yields. Games count on it.

### Saved moments

`states.rs` keeps everything that a program could notice: memory, threads, services and the GPU. Memory is copied once, and
going back only writes the pages that differ, which is why it is quick. The GPU first finishes all that it has, and its
results come back to memory. What services have in them cannot be written to a file, so a moment ends with the program.

### Time

Programs see the clock in `speed.rs`. It can go faster than the one on the wall, for fast forward, and back, for saved moments.

Services are in `services/`. A message arrives in thread-local memory, `ipc.rs` takes it apart, and a Rust function answers.
To add one:

1. Write a type that implements `Service`, or use `Simple` for a few commands.
2. Add its name in `services/mod.rs`.
3. Add names of commands in `names.rs`, for the log.

Unknown commands return an error and are logged once, which is the best list of what is missing.

Programs can also open screens of the system: a keyboard, web pages, the choice of an account, errors and controllers. The kernel
describes what is wanted and the program waits, until the window has an answer. Web pages come from the game's own files, and the
WebView2 of Windows shows them through wry.

## GPU: `renegademaxwell`

Knows the hardware, but draws nothing itself.

- **`lib.rs`** reads command lists and hands methods to the engines
- **`macros.rs`** runs the small programs that games upload
- **`three_d.rs`** reads registers when something is drawn, and describes it as a `Draw`
- **`two_d.rs`, `copy.rs`, `inline.rs`** copy and convert
- **`counters.rs`** counts what is seen. Reports first say that everything was, and are corrected once the host knows.
  The host never waits for a count: what is not there in time counts as seen
- **`shader.rs`** translates shaders to WGSL. Branches become a loop over blocks, registers become variables
- **`tiling.rs`, `astc.rs`** decode memory layouts and textures
- **`render.rs`** is the interface to whoever really draws

## Drawing: `renegaderender`

`GpuRenderer` implements that interface with wgpu. Draws with the same targets are collected into one pass. `AheadRenderer`
hands everything to another thread, and only answers itself what the guest must know at once. `Presenter` shows a finished
picture in the window.

`hosts.rs` chooses what WebGPU runs on, and falls back to something else if that does not work. `passes.rs` and `submit.rs`
collect work for the GPU, and pipelines are compiled on several threads at once.

`filter.rs` and `fsr.rs` make a picture larger, in shaders of their own. FSR has two steps: `enlarge` follows edges, and
`sharpen` brings back what looks soft. `frames.rs`, `rife/` and `lossless/` make pictures between two others. `lossless/` only
has a translator: the shaders themselves are read from the user's own file while the program runs.

A finished picture is copied to a texture of its own, so that the game can already draw on the original again. It never goes
through the memory of the CPU, except for screenshots.

## Films: `renegadevideo`

The console has a part that decodes films (NVDEC) and one that converts pictures (VIC). Programs give them lists of commands, which
write registers, and a structure in memory for each picture. `services/films.rs` in the kernel runs them on a thread of their own,
and increments syncpoints when a picture is in memory. The GPU waits there if a program tells it to.

- The hardware gets the slices of a film as they are, but the headers before them only as values. H.264 and H.265 want them, so
  they are written again. For VP9, the driver of the program works out all probabilities, and they go straight to the decoder
- The decoders are crates in Rust. Three have small additions, for what a console says and a file does not, such as which
  references are still there. They are in `vendor`
- The converter makes bands of a picture on several threads, with AVX2 where there is any. It works on the CPU, not in a shader,
  as its results have to be in guest memory
- The tests take small films apart as the driver of a console does, hand them over, and compare every picture with what the
  decoder makes of the same film directly

## Loading: `renegadeloader`

NRO, NSO and NPDM, and the packages NSP, XCI and NCA. Game data stays on disk and is read when it is asked for. All input is
untrusted. Encrypted content is recognised and refused. `mods.rs` puts files of mods over those of the game, and patches
programs.

## The program: `renegade`

- **`main.rs`** options, and runs without a window for tests
- **`app.rs`** the window. The launcher and games share it, and the same GPU device
- **`launch.rs`** starts programs, goes from one homebrew program to the next, and measures speed
- **`input.rs`** keyboards and gamepads
- **`data.rs`, `settings.rs`** what is kept for the user
- **`ui/`** `shell.rs` is the launcher, `menu.rs` the menu in games, `controls.rs` the page for keys, `theme.rs` colors and
  buttons, `scene.rs` the light behind it, `mark.rs` the logo

The light is only drawn anew while it moves, and the interface only when something changes.

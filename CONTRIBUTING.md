# Contributing to Renegade

Thank you for being here! Everything helps, from a typo to a new GPU engine.

## Rules without exceptions

1. **Nothing proprietary.** No leaked SDKs, no decompiled system modules or games, no keys, no firmware. If you have seen
   Nintendo's or NVIDIA's confidential source code, please do not work on the parts that it concerns.
2. **No piracy.** No links to games, and no code that decrypts them.
3. **Say where knowledge comes from.** Public documentation such as [Switchbrew](https://switchbrew.org), and your own tests,
   are good sources. Add them to [CREDITS.md](CREDITS.md) if they are new.
4. **Code of other projects** only if its license allows it, and with credit.

## Reporting a problem

Look whether it is known, then use the [form](https://github.com/TS-DEV-DEBUG-V2/Renegade/issues/new/choose). The log helps
most: `%APPDATA%\Renegade\last-run.txt`. It can contain folder names, so read it before you attach it.

## Working on the code

[docs/BUILDING.md](docs/BUILDING.md) tells how to build, [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) how things fit together.

```powershell
cargo build --profile quick
cargo test --workspace --profile quick
cargo fmt
python tools/header.py     # license header for new files
```

How the code is written:

- **High level.** Recreate what a service does, never load the console's own.
- **Fast.** Things that happen in every frame must not allocate or copy without need. Measure before and after.
- **Guest input is hostile.** Check every size and offset. A bad file ends in an error, not in a panic.
- **Comments say why,** in plain words. Names say what.
- **Report what is missing** once, with `renegadelog::once!` or a warning, instead of doing nothing silently.
- Internal parts have names like `renegaderender`, without dashes.

## Pull requests

- One topic each, and small if possible. Talk about large changes in an issue first.
- Tests for what you add. A bug fix has a test that failed before.
- Say what you tried it with. Screenshots are nice for anything that shows.
- Your contribution is licensed under the [AGPL-3.0](LICENSE), like the rest.

## Good places to start

- A service command that some homebrew asks for. The log tells which ones are missing
- Maxwell shader instructions
- Texture formats
- Trying homebrew, and adding it to [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md)
- Linux: building, and sound

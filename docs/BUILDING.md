# Building

Only 64-bit Windows is built and tested at the moment.

## What you need

- [Rust](https://rustup.rs) 1.95 or newer, with the GNU toolchain: `rustup default stable-x86_64-pc-windows-gnu`
- `windres`, which comes with MinGW, for the icon. Without it everything works, only the icon is missing
- Python 3, only for `tools/header.py`

## Building

```powershell
cargo build --release              # target\release\renegade.exe
cargo build --profile quick        # target\quick\renegade.exe, for daily work
cargo run --release -- game.nro    # build and start something
```

| Profile | Use |
| --- | --- |
| `release` | Optimized across all parts. Takes some minutes |
| `quick` | Almost as fast, and compiles much sooner |

## Tests

```powershell
cargo test --workspace --profile quick
```

Drawing tests need a graphics adapter, and are skipped without one.

Guest programs for tests are in `crates/*/tests/guest`: ARM64 assembly, and the `.bin` made from it by
`tools/assemble.sh`, which only needs Rust.

## Finding slow code

```powershell
cargo build --profile quick -p renegade --features profile
```

Such a build tells after a run without a window which instructions the JIT handed to the interpreter.

## Trying something without a window

```powershell
renegade game.nro --screenshot out.png --seconds 10 --press A@3 --press B@5.5
```

## A release

`tools/release.sh` builds without the paths of your computer in the program, and packs everything into a folder. On GitHub,
a tag such as `v0.4.0` starts the workflow that does the same and publishes the ZIP.

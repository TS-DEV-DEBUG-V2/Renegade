# ==================================================================================================
#
#   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
#   License: AGPL-v3.0
#
#   File:    tools/header.py
#   Part of: tools - helpers for working on Renegade
#
#   This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
#   runs on Windows and Linux. All of the console's system software is recreated at a high level,
#   guest code is compiled while it runs, and all graphics go through WebGPU.
#
#   Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
#   of the GNU Affero General Public License, as published by the Free Software Foundation. If you
#   let others use a changed version, also over a network, you have to offer them its source code
#   under the same license.
#
#   Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
#   even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
#   Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.
#
#   Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
#   Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
#   Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.
#
#   SPDX-License-Identifier: AGPL-3.0-only
#
# ==================================================================================================

"""Puts the license header at the start of every source file. Run it again after adding files: python tools/header.py"""
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
LINE = "=" * 98
WHAT = {
    "renegadecpu": "the ARM64 processor: memory, interpreter and the JIT for x86-64",
    "renegaderender": "drawing through WebGPU, and showing finished pictures",
    "renegadekernel": "Horizon OS, high level: threads, memory, IPC and all services",
    "renegadeloader": "opening homebrew and games that are already decrypted",
    "renegadelog": "the colorful log in the terminal",
    "renegademaxwell": "the guest's GPU: command engines, textures and shader translation",
    "renegade": "the program itself: launcher, window, controllers, sound and menus",
    "tools": "helpers for working on Renegade",
}
TEXT = """\
{line}

  Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
  License: AGPL-v3.0

  File:    {file}
  Part of: {part} - {what}

  This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
  runs on Windows and Linux. All of the console's system software is recreated at a high level,
  guest code is compiled while it runs, and all graphics go through WebGPU.

  Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
  of the GNU Affero General Public License, as published by the Free Software Foundation. If you
  let others use a changed version, also over a network, you have to offer them its source code
  under the same license.

  Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
  even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
  Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.

  Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
  Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
  Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.

  SPDX-License-Identifier: AGPL-3.0-only

{line}"""
MARK = "Renegade Switch Emulator ©"


def header(path, comment):
    file = path.relative_to(ROOT).as_posix()
    part = file.split("/")[1] if file.startswith("crates/") else "tools"
    text = TEXT.format(line=LINE, file=file, part=part, what=WHAT[part])
    return "\n".join(f"{comment} {line}".rstrip() for line in text.split("\n")) + "\n\n"


def main():
    changed = 0
    for kind, comment in {"*.rs": "//", "*.wgsl": "//", "*.py": "#"}.items():
        for folder in ("crates", "tools"):
            for path in (ROOT / folder).rglob(kind):
                old = path.read_text(encoding="utf-8")
                text = old
                if MARK in old[:400]:
                    # Up to the first line that is not part of the old header.
                    lines = old.split("\n")
                    end = next(i for i, line in enumerate(lines) if not line.startswith(comment))
                    text = "\n".join(lines[end:]).lstrip("\n")
                new = header(path, comment) + text
                if new != old:
                    path.write_text(new, encoding="utf-8", newline="\n")
                    changed += 1
    print(f"{changed} files changed")


if __name__ == "__main__":
    main()

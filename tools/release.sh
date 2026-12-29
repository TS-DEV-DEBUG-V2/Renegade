#!/bin/sh
# Builds the program for a release, without the paths of this computer in it, and packs it for Windows.
# usage: tools/release.sh
set -e
cd "$(dirname "$0")/.."
home=$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}" | sed 's/\\/\\\\/g')
here=$(cygpath -w "$PWD" | sed 's/\\/\\\\/g')
target=x86_64-pc-windows-gnu
cargo build --release --locked --target-dir target/dist -p renegade --config \
    "target.$target.rustflags=[\"--remap-path-prefix=$home=cargo\", \"--remap-path-prefix=$here=renegade\"]"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=renegade-$version-windows-x86_64
rm -rf "target/dist/$name" && mkdir -p "target/dist/$name"
cp target/dist/release/renegade.exe LICENSE README.md CREDITS.md THIRD-PARTY.md CHANGELOG.md "target/dist/$name/"
# The pictures and other documents are not in the package, so its README links to them.
web=github.com/TS-DEV-DEBUG-V2/Renegade
sed -i -E "s#src=\"docs/#src=\"https://raw.githubusercontent.com/TS-DEV-DEBUG-V2/Renegade/main/docs/#g; s#\]\((docs|crates|tools|ROADMAP|CONTRIBUTING|CODE_OF_CONDUCT|SECURITY)#](https://$web/blob/main/\1#g" "target/dist/$name/README.md"
echo "target/dist/$name"

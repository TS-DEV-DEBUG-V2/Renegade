#!/bin/sh
# Makes the 32-bit ARM programs of the CPU tests, with nothing but the installed Rust toolchain.
# usage: tools/assemble32.sh
set -e
folder=crates/renegadecpu/tests/guest32
work=target/assemble32
mkdir -p "$work"
lib="$(rustc --print sysroot)/lib/rustlib"
objcopy=$(find "$lib" -name 'rust-objcopy*' | head -1)
lld=$(find "$lib" -name 'rust-lld*' | head -1)
export RUSTC_BOOTSTRAP=1
cat > "$work/layout.ld" <<EOF
SECTIONS {
    . = 0x200000;
    .text : { *(.start) *(.text*) *(.rodata*) *(.data*) }
    /DISCARD/ : { *(.ARM*) *(.comment) }
}
EOF
flat() {
    "$lld" -flavor gnu -T "$work/layout.ld" "$work/$1.o" -o "$work/$1.elf"
    "$objcopy" -O binary "$work/$1.elf" "$folder/$1.bin"
}
compile() {
    rustc --edition 2024 --target "$2" -O -C target-cpu=cortex-a57 -C panic=abort -C relocation-model=static \
        -C codegen-units=1 --crate-type lib --emit=obj "$folder/small.rs" -o "$work/$1.o"
    flat "$1"
}
compile programs_arm armv7-unknown-linux-gnueabihf
compile programs_thumb thumbv7neon-unknown-linux-gnueabihf
# The instructions of the single checks come from the test itself.
touch "$folder/checks.bin"
RENEGADE_CHECKS="$PWD/$work/checks.s" cargo test --offline -q -p renegadecpu --test small_checks --profile quick \
    --target-dir target/quick -- --ignored write_the_instructions
cp "$folder/mixed.s" "$work/mixed.s"
cp crates/renegadekernel/tests/guest/small.s "$work/kernel.s"
for name in checks mixed kernel; do
cat > "$work/guest.rs" <<EOF
#![feature(no_core, lang_items, rustc_attrs)]
#![allow(internal_features)]
#![no_core]
#![crate_type = "lib"]
#[lang = "pointee_sized"] pub trait PointeeSized {}
#[lang = "meta_sized"] pub trait MetaSized: PointeeSized {}
#[lang = "sized"] pub trait Sized: MetaSized {}
#[rustc_builtin_macro] macro_rules! global_asm { () => {} }
#[rustc_builtin_macro] macro_rules! include_str { () => {} }
global_asm!(include_str!("$name.s"), options(raw));
EOF
rustc --target armv7a-none-eabi --emit=obj "$work/guest.rs" -o "$work/$name.o"
flat "$name"
done
mv "$folder/kernel.bin" crates/renegadekernel/tests/guest/small.bin

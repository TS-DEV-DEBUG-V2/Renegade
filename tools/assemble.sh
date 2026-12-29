#!/bin/sh
# Assembles an ARM64 .s file to a flat .bin next to it, with nothing but the installed Rust toolchain.
# usage: tools/assemble.sh crates/cpu/tests/guest/integer.s
set -e
src=$1
out=${src%.s}
work=target/assemble
mkdir -p "$work"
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
global_asm!(include_str!("../../$src"), options(raw));
EOF
RUSTC_BOOTSTRAP=1 rustc --target aarch64-unknown-none --emit=obj "$work/guest.rs" -o "$work/guest.o"
objcopy=$(find "$(rustc --print sysroot)/lib/rustlib" -name 'rust-objcopy*' | head -1)
"$objcopy" -O binary -j .text "$work/guest.o" "$out.bin"

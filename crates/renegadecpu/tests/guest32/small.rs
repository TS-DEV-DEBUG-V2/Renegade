// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/guest.rs
//   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
//
//   This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
//   runs on Windows and Linux. All of the console's system software is recreated at a high level,
//   guest code is compiled while it runs, and all graphics go through WebGPU.
//
//   Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
//   of the GNU Affero General Public License, as published by the Free Software Foundation. If you
//   let others use a changed version, also over a network, you have to offer them its source code
//   under the same license.
//
//   Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
//   even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
//   Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.
//
//   Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
//   Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
//   Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.
//
//   SPDX-License-Identifier: AGPL-3.0-only
//
// ==================================================================================================

//! What the compiler needs to make programs for 32-bit ARM without having its libraries for it.
#![feature(no_core, lang_items, rustc_attrs, intrinsics, auto_traits)]
#![allow(internal_features, dead_code)]
#![no_core]
#![no_std]
#![no_main]

#[lang = "pointee_sized"]
pub trait PointeeSized {}
#[lang = "meta_sized"]
pub trait MetaSized: PointeeSized {}
#[lang = "sized"]
pub trait Sized: MetaSized {}
#[lang = "legacy_receiver"]
pub trait LegacyReceiver {}
impl<T: PointeeSized> LegacyReceiver for &T {}
impl<T: PointeeSized> LegacyReceiver for &mut T {}
#[lang = "copy"]
pub trait Copy {}
#[lang = "sync"]
unsafe auto trait Sync {}
#[lang = "freeze"]
unsafe auto trait Freeze {}
#[lang = "drop_in_place"]
unsafe fn drop_in_place<T: PointeeSized>(_: *mut T) {}

macro_rules! binary {
    ($name:literal $tr:ident $f:ident $op:tt: $($t:ty)*) => {
        #[lang = $name]
        pub trait $tr<Rhs = Self> {
            type Output;
            fn $f(self, rhs: Rhs) -> Self::Output;
        }
        $(impl $tr for $t {
            type Output = $t;
            #[inline(always)]
            fn $f(self, rhs: $t) -> $t { self $op rhs }
        })*
    };
}

binary!("add" Add add +: u8 i8 u16 i16 u32 i32 u64 i64 usize isize f32 f64);
binary!("sub" Sub sub -: u8 i8 u16 i16 u32 i32 u64 i64 usize isize f32 f64);
binary!("mul" Mul mul *: u8 i8 u16 i16 u32 i32 u64 i64 usize isize f32 f64);
binary!("div" Div div /: f32 f64);
binary!("bitand" BitAnd bitand &: u8 i8 u16 i16 u32 i32 u64 i64 usize bool);
binary!("bitor" BitOr bitor |: u8 i8 u16 i16 u32 i32 u64 i64 usize bool);
binary!("bitxor" BitXor bitxor ^: u8 i8 u16 i16 u32 i32 u64 i64 usize bool);

macro_rules! shift {
    ($name:literal $tr:ident $f:ident $op:tt: $($t:ty)*) => {
        #[lang = $name]
        pub trait $tr<Rhs = Self> {
            type Output;
            fn $f(self, rhs: Rhs) -> Self::Output;
        }
        $(impl $tr<u32> for $t {
            type Output = $t;
            #[inline(always)]
            fn $f(self, rhs: u32) -> $t { self $op rhs }
        })*
    };
}

shift!("shl" Shl shl <<: u8 i8 u16 i16 u32 i32 u64 i64 usize);
shift!("shr" Shr shr >>: u8 i8 u16 i16 u32 i32 u64 i64 usize);

#[lang = "neg"]
pub trait Neg {
    type Output;
    fn neg(self) -> Self::Output;
}
#[lang = "not"]
pub trait Not {
    type Output;
    fn not(self) -> Self::Output;
}
macro_rules! numbers {
    ($($t:ty)*) => {$(
        impl Copy for $t {}
        impl PartialEq for $t {
            #[inline(always)]
            fn eq(&self, o: &$t) -> bool { *self == *o }
            #[inline(always)]
            fn ne(&self, o: &$t) -> bool { *self != *o }
        }
        impl PartialOrd for $t {
            #[inline(always)]
            fn lt(&self, o: &$t) -> bool { *self < *o }
            #[inline(always)]
            fn le(&self, o: &$t) -> bool { *self <= *o }
            #[inline(always)]
            fn gt(&self, o: &$t) -> bool { *self > *o }
            #[inline(always)]
            fn ge(&self, o: &$t) -> bool { *self >= *o }
        }
    )*};
}
#[lang = "eq"]
pub trait PartialEq<Rhs: PointeeSized = Self>: PointeeSized {
    fn eq(&self, other: &Rhs) -> bool;
    fn ne(&self, other: &Rhs) -> bool;
}
#[lang = "partial_ord"]
pub trait PartialOrd<Rhs: PointeeSized = Self>: PartialEq<Rhs> + PointeeSized {
    fn lt(&self, other: &Rhs) -> bool;
    fn le(&self, other: &Rhs) -> bool;
    fn gt(&self, other: &Rhs) -> bool;
    fn ge(&self, other: &Rhs) -> bool;
}
numbers!(u8 i8 u16 i16 u32 i32 u64 i64 usize isize bool f32 f64 char);
macro_rules! neg { ($($t:ty)*) => {$(impl Neg for $t { type Output = $t; #[inline(always)] fn neg(self) -> $t { -self } })*}; }
macro_rules! not { ($($t:ty)*) => {$(impl Not for $t { type Output = $t; #[inline(always)] fn not(self) -> $t { !self } })*}; }
neg!(i8 i16 i32 i64 f32 f64);
not!(u8 i8 u16 i16 u32 i32 u64 i64 usize bool);
impl<T: PointeeSized> Copy for *mut T {}
impl<T: PointeeSized> Copy for *const T {}

#[rustc_intrinsic]
pub const unsafe fn unchecked_div<T: Copy>(x: T, y: T) -> T;
#[rustc_intrinsic]
pub const unsafe fn unchecked_rem<T: Copy>(x: T, y: T) -> T;
#[inline(always)]
pub fn rotate_left(x: u32, by: u32) -> u32 {
    x << (by & 31) | x >> (32 - by & 31)
}
#[rustc_intrinsic]
pub const fn ctlz<T: Copy>(x: T) -> u32;
#[rustc_intrinsic]
pub const fn bswap<T: Copy>(x: T) -> T;
#[rustc_intrinsic]
pub const fn saturating_add<T: Copy>(x: T, y: T) -> T;
#[rustc_intrinsic]
pub const fn saturating_sub<T: Copy>(x: T, y: T) -> T;
#[rustc_intrinsic]
pub fn sqrtf32(x: f32) -> f32;
#[rustc_intrinsic]
pub fn sqrtf64(x: f64) -> f64;

#[rustc_builtin_macro]
macro_rules! include {
    () => {};
}

include!("programs.rs");

#[unsafe(no_mangle)]
#[unsafe(link_section = ".start")]
pub unsafe extern "C" fn _start(which: u32, data: usize, count: u32) -> u32 {
    unsafe { program(which, data, count) }
}

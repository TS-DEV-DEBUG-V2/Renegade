// Programs that are compiled both for 32-bit ARM and for the host, which have to get the same answers.
//
// They only use what `small.rs` has. Each gets memory with `count` random words, and may write to it.

#[inline(always)]
unsafe fn word(data: usize, i: u32) -> *mut u32 {
    (data + i as usize * 4) as *mut u32
}

unsafe fn whole_numbers(data: usize, count: u32) -> u32 {
    unsafe {
        let (mut a, mut b, mut c) = (0x1234_5678u32, 0x9abc_def0u32, 0i32);
        let mut i = 0;
        while i < count {
            let v = *word(data, i);
            a = rotate_left(a, 5) + (v ^ b) * 0x9e37_79b1;
            b = (b >> (v & 31)) ^ (a << 3) | (v & 0xff00);
            c = c + ((v as i32) >> (a & 31)) - (b as i32 * 7);
            a = a ^ unchecked_div(v, (b & 0xffff) | 1) + unchecked_rem(a, 1000);
            c = c ^ unchecked_div(v as i32, (b as i32 >> 16) | 1);
            a = a + ctlz(v) + bswap(b);
            if a > b && c < 0 || v & 0x10 == 0 {
                b = b - a;
            } else if c as u32 > a {
                c = c - 1;
            }
            *word(data, i) = a ^ c as u32;
            i = i + 1;
        }
        a ^ b ^ c as u32
    }
}

unsafe fn long_numbers(data: usize, count: u32) -> u32 {
    unsafe {
        let (mut a, mut b) = (0x0123_4567_89ab_cdefu64, -5i64);
        let mut i = 0;
        while i + 1 < count {
            let v = (*word(data, i) as u64) << 32 | *word(data, i + 1) as u64;
            a = a * 0x5851_f42d_4c95_7f2d + v;
            b = b + (v as i64 >> (a as u32 & 63)) - (a >> (v as u32 & 63)) as i64;
            a = a ^ (b as u64) << (v as u32 >> 8 & 63);
            b = b + (*word(data, i) as i32 as i64) * (*word(data, i + 1) as i32 as i64);
            a = a + (a as u32 as u64) * (v as u32 as u64);
            if (b < a as i64) ^ (a > v) {
                b = -b;
            }
            if a == v || b <= 77 {
                a = a - 1;
            }
            i = i + 1;
        }
        (a ^ a >> 32 ^ b as u64 ^ (b >> 32) as u64) as u32
    }
}

unsafe fn small_numbers(data: usize, count: u32) -> u32 {
    unsafe {
        let mut sum = 1u32;
        let mut i = 0;
        while i < count * 2 {
            let at = data + i as usize * 2;
            let (half, other) = (*(at as *mut i16), *((data + (count * 2 - 1 - i) as usize * 2) as *mut u16));
            let (byte, last) = (*(at as *mut i8), *((at + 1) as *mut u8));
            let v = half as i32 * other as i16 as i32 + byte as i32 - last as i32;
            sum = sum * 31 + v as u32;
            sum = sum + saturating_add(half, other as i16) as u32;
            sum = sum ^ saturating_sub(last, byte as u8) as u32;
            sum = sum + saturating_add(sum as i32, v << 9) as u32;
            *(at as *mut u16) = (sum >> 7) as u16;
            *(at as *mut u8) = (v >> 3) as u8;
            i = i + 1;
        }
        sum
    }
}

unsafe fn choices(data: usize, count: u32) -> u32 {
    unsafe {
        let (mut a, mut b) = (1u32, 2u32);
        let mut i = 0;
        while i < count {
            let v = *word(data, i);
            match v & 15 {
                0 => a = a + b,
                1 => b = b * 3 + v,
                2 => a = a ^ b >> 3,
                3 => a = recursive(v >> 28, b),
                4 => b = a - v,
                5 => a = a * a + 1,
                6 => b = b ^ 0xffff,
                7 => a = rotate_left(b, v >> 4 & 31),
                8 => {
                    a = a + 1;
                    b = recursive(v >> 29, a);
                }
                9 => b = b | 1,
                10 => a = a & !v,
                11 => b = bswap(a),
                _ => a = a + v,
            }
            i = i + 1;
        }
        a ^ b
    }
}

#[inline(never)]
fn recursive(depth: u32, v: u32) -> u32 {
    if depth == 0 { v } else { recursive(depth - 1, v * 5 + depth) ^ recursive(depth >> 1, v + 1) }
}

/// Numbers that are neither huge nor anything else that is special.
#[inline(always)]
unsafe fn real(data: usize, i: u32) -> f32 {
    unsafe { (*word(data, i) as i32 >> 8) as f32 * 0.001 }
}

unsafe fn reals(data: usize, count: u32) -> u32 {
    unsafe {
        let (mut a, mut b, mut hits) = (1.5f32, -0.25f64, 0u32);
        let mut i = 0;
        while i + 1 < count {
            let (x, y) = (real(data, i), real(data, i + 1));
            a = a * 0.5 + x * y - x / (y * y + 1.0);
            b = b * 0.75 - (x as f64 - y as f64 * 3.0) / (b * b + 2.0);
            if x < y {
                hits = hits + 1;
            }
            if a >= b as f32 {
                hits = hits + 0x100;
            }
            if x == y || b != b {
                hits = hits + 0x1_0000;
            }
            a = a + sqrtf32(x * x + 1.0) - sqrtf64(b * b + 3.0) as f32;
            hits = hits * 3 + (x * 0.1) as i32 as u32 + (b * 100.0) as i32 as u32 + (y as f64 * 0.3) as u32;
            a = a + (hits & 0xffff) as f32 + (hits as i32 >> 20) as f64 as f32;
            *(word(data, i) as *mut f32) = if a > 1.0e9 { -a } else { a };
            if a > 1.0e12 || a < -1.0e12 {
                a = 2.0;
            }
            i = i + 1;
        }
        hits ^ *(&a as *const f32 as *const u32) ^ *(&b as *const f64 as *const u32)
    }
}

/// Loops that the compiler does with vectors.
unsafe fn many_at_once(data: usize, count: u32) -> u32 {
    unsafe {
        let (half, n) = (count >> 1, count >> 1);
        let second = data + half as usize * 4;
        let mut i = 0;
        while i < n {
            let p = word(data, i);
            *p = *p * 3 + (*word(second, i) >> 5);
            i = i + 1;
        }
        i = 0;
        while i < n * 2 {
            let (p, q) = ((data + i as usize * 2) as *mut i16, (second + i as usize * 2) as *mut i16);
            let (a, b) = (*p, *q);
            *p = if a > b { a - b } else { (a >> 2) * b };
            i = i + 1;
        }
        i = 0;
        while i < n * 4 {
            let (p, q) = ((data + i as usize) as *mut u8, (second + i as usize) as *mut u8);
            *q = saturating_add(*p, *q) ^ 0x55;
            i = i + 1;
        }
        i = 0;
        while i < n {
            let v = real(second, i);
            *(word(data, i) as *mut f32) = v * 2.5 + real(data, i) * v;
            i = i + 1;
        }
        let (mut sum, mut wide, mut most) = (0u32, 0i64, 0i32);
        i = 0;
        while i < n * 4 {
            sum = sum + *((second + i as usize) as *mut u8) as u32;
            i = i + 1;
        }
        i = 0;
        while i < n {
            let v = *word(data, i) as i32;
            wide = wide + v as i64;
            most = if v > most { v } else { most };
            i = i + 1;
        }
        // Parts of structures, which are taken apart.
        i = 0;
        while i + 3 < n {
            let p = word(second, i);
            let (r, g, b, a) = (*p, *word(second, i + 1), *word(second, i + 2), *word(second, i + 3));
            *p = r + g;
            *word(second, i + 1) = g ^ b;
            *word(second, i + 2) = b - a;
            *word(second, i + 3) = a + 7;
            i = i + 4;
        }
        sum ^ wide as u32 ^ (wide >> 32) as u32 ^ most as u32
    }
}

pub unsafe fn program(which: u32, data: usize, count: u32) -> u32 {
    unsafe {
        match which {
            0 => whole_numbers(data, count),
            1 => long_numbers(data, count),
            2 => small_numbers(data, count),
            3 => choices(data, count),
            4 => reals(data, count),
            _ => many_at_once(data, count),
        }
    }
}

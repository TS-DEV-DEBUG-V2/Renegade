// Known answers for integer code. Ends with svc 0, and x0 holds the number of the failed check, or 0.
// x28 points to writable memory.
.arch armv8-a+crc
.text
.macro check reg, value
    add x27, x27, #1
    ldr x26, =\value
    cmp \reg, x26
    b.ne fail
.endm
    mov x27, #0
    mov x1, #-7
    mov x2, #2
    sdiv x3, x1, x2
    check x3, 0xfffffffffffffffd
    mov x4, xzr
    udiv x3, x1, x4
    check x3, 0
    mov w1, #0x80000000
    mov w2, #-1
    sdiv w3, w1, w2
    check x3, 0x80000000
    ldr x1, =0x123456789abcdef0
    ror x3, x1, #4
    check x3, 0x0123456789abcdef
    rev x3, x1
    check x3, 0xf0debc9a78563412
    rev32 x3, x1
    check x3, 0x78563412f0debc9a
    rev16 w3, w1
    check x3, 0xbc9af0de
    rbit w3, w1
    check x3, 0xf7b3d59
    ubfx x3, x1, #8, #12
    check x3, 0xcde
    sbfx x3, x1, #4, #8
    check x3, 0xffffffffffffffef
    mov x3, #-1
    bfi x3, x1, #16, #8
    check x3, 0xfffffffffff0ffff
    lsl w3, w1, #28
    check x3, 0
    clz x3, x1
    check x3, 3
    clz w3, wzr
    check x3, 32
    cls x3, xzr
    check x3, 63
    ldr x2, =0xfedcba9876543210
    umulh x3, x1, x2
    check x3, 0x121fa00ad77d7422
    smulh x3, x1, x2
    check x3, 0xffeb49923cc09532
    mov w1, #0
    ldr x2, =0x3837363534333231
    mov w4, #-1
    crc32x w3, w4, x2
    mov w5, #0x39
    crc32b w3, w3, w5
    mvn w3, w3
    check x3, 0xcbf43926
    crc32cx w3, w4, x2
    crc32cb w3, w3, w5
    mvn w3, w3
    check x3, 0xe3069283
    // 128-bit add and subtract
    mov x1, #-1
    adds x3, x1, #1
    adc x3, xzr, xzr
    check x3, 1
    mov x4, #1
    subs x3, xzr, x4
    sbc x3, xzr, xzr
    check x3, 0xffffffffffffffff
    // conditions, checked at the end because the checks change the flags
    mov w1, #5
    cmp w1, #9
    csel x3, x1, xzr, lo
    cset x4, gt
    ccmp w1, #5, #0, lt
    cset x5, eq
    ccmp w1, #5, #0b1000, ne
    cset x6, mi
    cmn w1, #5
    cneg x7, x1, ne
    check x3, 5
    check x4, 0
    check x5, 1
    check x6, 1
    check x7, 0xfffffffffffffffb
    // memory
    ldr x1, =0x8899aabbccddeeff
    str x1, [x28, #8]!
    ldrsb x3, [x28]
    check x3, 0xffffffffffffffff
    ldrsh w3, [x28, #2]
    check x3, 0xffffccdd
    ldrsw x3, [x28, #4]
    check x3, 0xffffffff8899aabb
    stp x1, x27, [x28], #16
    ldp x4, x5, [x28, #-16]
    sub x3, x27, x5
    check x3, 0
    check x4, 0x8899aabbccddeeff
    mov w6, #-8
    ldr w3, [x28, w6, sxtw]
    sub x3, x3, x5
    check x3, 0
    ldr q0, [x28, #-16]
    str q0, [x28]
    ldr x3, [x28]
    check x3, 0x8899aabbccddeeff
    // exclusives
    ldxr x3, [x28]
    stxr w4, x27, [x28]
    check x4, 0
    stxr w4, x27, [x28]
    check x4, 1
    // between general and vector registers
    ldr x1, =0x8000000000000081
    dup v0.16b, w1
    umov x3, v0.d[1]
    check x3, 0x8181818181818181
    smov x3, v0.b[3]
    check x3, 0xffffffffffffff81
    smov w3, v0.h[3]
    check x3, 0xffff8181
    ins v0.d[1], x1
    mov w3, v0.s[2]
    check x3, 0x81
    fmov x3, v0.d[1]
    check x3, 0x8000000000000081
    scvtf d0, x1
    fcvtzs x3, d0
    check x3, 0x8000000000000000
    ucvtf s0, w1
    fcvtnu w3, s0
    check x3, 0x81
    fmov d1, #2.5
    fcvtzs w3, d1, #4
    check x3, 40
    fcvtas w3, d1
    check x3, 3
    fneg d2, d1
    fcvtms x3, d2
    check x3, 0xfffffffffffffffd
    fcmp d1, d2
    fcsel d3, d1, d2, gt
    fccmp d1, d1, #0, gt
    cset x4, eq
    fcmp d2, #0.0
    cset x5, mi
    fmov x3, d3
    check x3, 0x4004000000000000
    check x4, 1
    check x5, 1
    // structure loads and stores
    ldr x1, =0x0706050403020100
    ldr x2, =0x0f0e0d0c0b0a0908
    ldr x4, =0x1716151413121110
    stp x1, x2, [x28]
    str x4, [x28, #16]
    mov x5, x28
    ld3 {v4.8b, v5.8b, v6.8b}, [x5], #24
    sub x3, x5, x28
    check x3, 24
    fmov x3, d5
    check x3, 0x1613100d0a070401
    st3 {v4.8b, v5.8b, v6.8b}, [x28]
    ldr x3, [x28, #8]
    check x3, 0x0f0e0d0c0b0a0908
    ld1r {v7.4h}, [x28]
    fmov x3, d7
    check x3, 0x0100010001000100
    ld1 {v7.s}[1], [x5]
    ld2 {v8.h, v9.h}[2], [x28]
    umov w3, v9.h[2]
    check x3, 0x0302
    ld1 {v10.16b, v11.16b}, [x28]
    fmov x3, v10.d[1]
    check x3, 0x0f0e0d0c0b0a0908
    st1 {v5.b}[7], [x28]
    ldrb w3, [x28]
    check x3, 0x16
    // calls: fib(20)
    mov sp, x28
    add sp, sp, #0x800
    mov x0, #20
    bl fib
    mov x3, x0
    check x3, 6765
    adr x1, 1f
    br x1
    b fail
1:  mov x0, #0
    svc #0
fail:
    mov x0, x27
    svc #0
fib:
    cmp x0, #2
    b.lo 2f
    stp x29, x30, [sp, #-32]!
    str x19, [sp, #16]
    mov x19, x0
    sub x0, x0, #1
    bl fib
    sub x1, x19, #2
    mov x19, x0
    mov x0, x1
    bl fib
    add x0, x0, x19
    ldr x19, [sp, #16]
    ldp x29, x30, [sp], #32
2:  ret
    .ltorg

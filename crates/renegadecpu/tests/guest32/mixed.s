@ Checks itself. Returns 0, or the number of the first check that failed. Register 1 has an address to write to.
.syntax unified
.cpu cortex-a57
.fpu crypto-neon-fp-armv8
.section .start,"ax"
.arm
    push {r4-r11, lr}
    vpush {d8-d15}
    mov r4, r1
    mov r0, #1
    @ Exclusive access of each size.
    mov r5, #40
    str r5, [r4]
1:  ldrex r6, [r4]
    add r6, r6, #2
    strex r7, r6, [r4]
    cmp r7, #0
    bne 1b
    ldr r8, [r4]
    cmp r8, #42
    bne fail
    mov r0, #2
    ldrexb r6, [r4]
    clrex
    strexb r7, r6, [r4]
    cmp r7, #1
    bne fail
    mov r0, #3
    ldr r2, =0x11223344
    ldr r3, =0x55667788
    strd r2, r3, [r4, #8]
    add r9, r4, #8
    ldrexd r6, r7, [r9]
    add r6, r6, #1
    sub r7, r7, #1
    strexd r10, r6, r7, [r9]
    cmp r10, #0
    bne fail
    ldrd r10, r11, [r4, #8]
    add r2, r2, #1
    sub r3, r3, #1
    cmp r10, r2
    cmpeq r11, r3
    bne fail
    @ Storage of the thread.
    mov r0, #4
    mcr p15, 0, r2, c13, c0, 2
    mrc p15, 0, r6, c13, c0, 2
    cmp r6, r2
    bne fail
    mrc p15, 0, r6, c13, c0, 3
    ldr r7, =0x12345000
    cmp r6, r7
    bne fail
    @ To Thumb and back.
    mov r0, #5
    mov r5, #10
    blx thumb_add
    cmp r5, #33
    bne fail
    ldr r6, =thumb_add
    blx r6
    cmp r5, #56
    bne fail
    @ Flags of parts.
    mov r0, #6
    ldr r6, =0x01ff01ff
    ldr r7, =0x01010101
    uadd8 r8, r6, r7
    ldr r9, =0x02000200
    cmp r8, r9
    bne fail
    ldr r6, =0xaaaaaaaa
    ldr r7, =0xbbbbbbbb
    sel r8, r6, r7
    ldr r9, =0xbbaabbaa
    cmp r8, r9
    bne fail
    @ Floating point status, and comparisons whose flags are used late.
    mov r0, #7
    vmov.f32 s0, #1.0
    vmov.f32 s1, #2.0
    vcmp.f32 s0, s1
    adds r6, r6, #0
    add r6, r6, #1
    vmrs APSR_nzcv, fpscr
    bpl fail
    vmrs r6, fpscr
    and r6, r6, #0xf0000000
    cmp r6, #0x80000000
    bne fail
    @ Conditions in a row, one of which changes the flags.
    mov r0, #8
    mov r6, #5
    cmp r6, #5
    moveq r7, #1
    addeq r7, r7, #6
    subseq r8, r6, #9
    movmi r9, #3
    movpl r9, #4
    add r7, r7, r9
    cmp r7, #10
    bne fail
    @ The program counter as a number, and a jump through memory.
    mov r0, #9
    add r6, pc, #0
here:
    nop
    adr r7, here
    add r7, r7, #4
    cmp r6, r7
    bne fail
    ldr pc, =landed
    b fail
landed:
    @ Half precision.
    mov r0, #10
    vmov.f32 s4, #3.5
    vcvtb.f16.f32 s5, s4
    vcvtt.f16.f32 s5, s4
    vmov r6, s5
    ldr r7, =0x43004300
    cmp r6, r7
    bne fail
    vcvtt.f32.f16 s6, s5
    vcmp.f32 s6, s4
    vmrs APSR_nzcv, fpscr
    bne fail
    mov r0, #0
fail:
    vpop {d8-d15}
    pop {r4-r11, pc}
.ltorg

.thumb
.thumb_func
thumb_add:
    cmp r5, #12
    ite lt
    addlt r5, #20
    addge r5, #20
    cbz r5, 2f
    itt ne
    addne r5, #1
    addne r5, #2
2:  bx lr

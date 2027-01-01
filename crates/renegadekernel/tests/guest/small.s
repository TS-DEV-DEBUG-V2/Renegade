@ A program with 32-bit code. It looks at its memory, starts threads that count under a lock, talks to a service, and says
@ so. Every failure ends in `Break`.
.syntax unified
.cpu cortex-a57
.fpu crypto-neon-fp-armv8
.section .start,"ax"
.arm
    @ Time: halves in two registers, and it goes on.
    svc 0x1e
    mov r4, r0
    mov r5, r1
    ldr r0, =2000000            @ Two milliseconds.
    mov r1, #0
    svc 0x0b
    svc 0x1e
    subs r0, r0, r4
    sbcs r1, r1, r5
    bne fail
    ldr r2, =30000
    cmp r0, r2
    blo fail

    @ The heap: where it begins, and that it can be used.
    mov r1, #4
    ldr r2, =0xffff8001
    mov r0, #0
    mov r3, #0
    svc 0x29
    cmp r0, #0
    bne fail
    cmp r2, #0
    bne fail
    mov r6, r1
    mov r1, #0x200000
    svc 0x01
    cmp r0, #0
    bne fail
    cmp r1, r6
    bne fail
    ldr r8, =data
    str r6, [r8, #8]

    @ Three threads in Thumb, each of which counts to 1000 under one lock.
    mov r7, #0
start_one:
    add r3, r6, #0x10000
    add r3, r3, r7, lsl #16     @ Stack.
    ldr r1, =counting
    mov r2, r7
    mov r0, #44
    mvn r4, #1                  @ The usual core.
    svc 0x08
    cmp r0, #0
    bne fail
    add r2, r8, #12
    str r1, [r2, r7, lsl #2]
    mov r0, r1
    svc 0x09
    cmp r0, #0
    bne fail
    add r7, r7, #1
    cmp r7, #3
    bne start_one
    mov r7, #0
wait_one:
    add r1, r8, #12
    add r1, r1, r7, lsl #2
    mov r2, #1
    mvn r0, #0
    mvn r3, #0
    svc 0x18
    cmp r0, #0
    bne fail
    add r7, r7, #1
    cmp r7, #3
    bne wait_one
    ldr r0, [r8, #4]
    ldr r1, =3000
    cmp r0, r1
    bne fail

    @ The list of services, and its first command.
    ldr r1, =port
    svc 0x1f
    cmp r0, #0
    bne fail
    mov r9, r1
    mrc p15, 0, r4, c13, c0, 3
    mov r0, #4
    str r0, [r4]
    ldr r0, =0x80000008
    str r0, [r4, #4]
    mov r0, #0
    str r0, [r4, #8]
    str r0, [r4, #12]
    ldr r0, =0x49434653
    str r0, [r4, #16]
    mov r0, #0
    str r0, [r4, #20]
    str r0, [r4, #24]
    str r0, [r4, #28]
    str r0, [r4, #32]
    str r0, [r4, #36]
    mov r0, r9
    svc 0x21
    cmp r0, #0
    bne fail
    ldr r0, [r4, #16]
    ldr r1, =0x4f434653
    cmp r0, r1
    bne fail
    ldr r0, [r4, #24]
    cmp r0, #0
    bne fail

    ldr r0, =hello
    mov r1, #37
    svc 0x27
    svc 0x07
fail:
    mov r0, #0
    svc 0x26
.ltorg

.thumb
.thumb_func
counting:
    ldr r8, =data
    ldr r7, =1000
    mrc p15, 0, r9, c13, c0, 3
    add r1, r8, r0, lsl #2
    ldr r6, [r1, #12]
    cbnz r6, 1f
    b broken
1:  ldrex r0, [r8]
    cbnz r0, 3f
    strex r1, r6, [r8]
    cmp r1, #0
    bne 1b
    dmb sy
    b inside
3:  clrex
    orr r1, r0, #0x40000000
    cmp r0, r1
    beq 4f
2:  ldrex r2, [r8]
    cmp r2, r0
    bne 1b
    strex r3, r1, [r8]
    cmp r3, #0
    bne 2b
4:  bic r0, r1, #0x40000000
    mov r1, r8
    mov r2, r6
    svc 0x1a
    cmp r0, #0
    bne broken
    ldr r0, [r8]
    bic r0, r0, #0x40000000
    cmp r0, r6
    bne 1b
inside:
    ldr r0, [r8, #4]
    adds r0, #1
    str r0, [r8, #4]
    dmb sy
5:  ldrex r0, [r8]
    cmp r0, r6
    bne 6f
    movs r1, #0
    strex r2, r1, [r8]
    cmp r2, #0
    bne 5b
    b 7f
6:  clrex
    mov r0, r8
    svc 0x1b
7:  subs r7, #1
    bne 1b
    svc 0x0a
broken:
    movs r0, #1
    svc 0x26
.ltorg

.section .rodata,"a"
port: .asciz "sm:"
hello: .ascii "Renegade says hello from 32-bit code\n"
hello_end:

.section .data,"aw"
.balign 4096
data:                           @ The lock, the count, the heap and three handles.
    .word 0                     @ The lock.
count: .word 0
heap: .word 0
handles: .word 0, 0, 0
.balign 4096

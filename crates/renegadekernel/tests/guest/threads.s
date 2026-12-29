// A small homebrew NRO. Three workers add to a counter under a lock that they fight over, the last one signals a
// condition variable, and an event is handed over. Prints what happened.
.text
start:
    b main
    .word 0
    .quad 0
    .ascii "NRO0"
    .word 0
    .word end - start
    .word 0
    .word 0, 0x1000             // text
    .word 0x1000, 0x1000        // rodata
    .word 0x2000, 0x1000        // data
    .word 0x4000                // bss
    .org 0x80

.macro svc_ok number
    svc #\number
    cbnz w0, failed
.endm

main:
    mov x29, x30
    // The homebrew config starts with the main thread handle.
    ldr x19, [x0, #8]
    adr x20, lock_word
    // heap
    mov w1, #0x200000
    svc_ok 0x01
    str x1, [x1, #0x100]
    // memory query on the code
    sub sp, sp, #0x40
    mov x0, sp
    adr x2, start
    svc_ok 0x06
    ldr w3, [sp, #16]
    cmp w3, #3
    b.ne failed
    ldr w3, [sp, #24]
    cmp w3, #5
    b.ne failed
    svc_ok 0x45                 // event
    stp w1, w2, [x20, #12]
    // start three workers
    mov w21, #0
1:  adr x1, worker
    mov x2, x21
    add x3, x20, #0x1000
    add x3, x3, x21, lsl #12
    add x3, x3, #0x1000
    mov w4, #44
    mov w5, #0
    svc_ok 0x08
    add x4, x20, #32
    str w1, [x4, x21, lsl #2]
    add w21, w21, #1
    cmp w21, #3
    b.ne 1b
    mov w21, #0
2:  add x4, x20, #32
    ldr w0, [x4, x21, lsl #2]
    svc_ok 0x09
    add w21, w21, #1
    cmp w21, #3
    b.ne 2b
    // wait on the condition variable until all workers are done
    bl lock
3:  ldr w8, [x20, #8]
    cmp w8, #3
    b.eq 4f
    mov x0, x20
    add x1, x20, #4
    mov w2, w19
    mov x3, #-1
    svc_ok 0x1c
    b 3b
4:  bl unlock
    // the event was signaled by worker 0
    add x1, x20, #16
    mov w2, #1
    mov x3, #0
    svc_ok 0x18
    // every worker thread ends
    mov w21, #0
5:  add x1, x20, #32
    add x1, x1, x21, lsl #2
    mov w2, #1
    mov x3, #-1
    svc_ok 0x18
    add w21, w21, #1
    cmp w21, #3
    b.ne 5b
    // a wait that has to time out
    svc_ok 0x45
    str w2, [sp]
    mov x1, sp
    mov w2, #1
    mov x3, #1000
    svc #0x18
    mov w8, #0xea01
    cmp w0, w8
    b.ne failed
    ldr w8, [x20, #24]
    mov w9, #3000
    cmp w8, w9
    b.ne failed
    adr x0, good
    mov x1, #good_end - good
    svc_ok 0x27
    add sp, sp, #0x40
    mov x0, #0
    mov x30, x29
    ret
failed:
    adr x0, bad
    mov x1, #bad_end - bad
    svc #0x27
    svc #0x07

worker:
    mov x22, x0
    adr x20, lock_word
    add x4, x20, #32
    ldr w19, [x4, x22, lsl #2]
    mov w23, #1000
1:  bl lock
    ldr w24, [x20, #24]
    // Giving up the core inside the lock makes the others run into it.
    tst w23, #15
    b.ne 2f
    mov x0, #0
    svc #0x0b
2:  add w24, w24, #1
    str w24, [x20, #24]
    bl unlock
    subs w23, w23, #1
    b.ne 1b
    cbnz x22, 3f
    ldr w0, [x20, #12]
    svc_ok 0x11
3:  bl lock
    ldr w8, [x20, #8]
    add w8, w8, #1
    str w8, [x20, #8]
    add x0, x20, #4
    mov w1, #-1
    svc_ok 0x1d
    bl unlock
    svc #0x0a

// The lock at x20, taken as the thread whose handle is w19.
lock:
1:  ldaxr w8, [x20]
    cbnz w8, 2f
    stxr w9, w19, [x20]
    cbnz w9, 1b
    ret
2:  tbnz w8, #30, 3f
    orr w8, w8, #0x40000000
    stxr w9, w8, [x20]
    cbnz w9, 1b
3:  and w0, w8, #0xbfffffff
    mov x1, x20
    mov w2, w19
    svc #0x1a
    ldr w8, [x20]
    and w8, w8, #0xbfffffff
    cmp w8, w19
    b.ne 1b
    ret
unlock:
    ldaxr w8, [x20]
    cmp w8, w19
    b.ne 1f
    stlxr w9, wzr, [x20]
    cbnz w9, unlock
    ret
1:  mov x0, x20
    svc #0x1b
    ret

    .org 0x1000
good: .ascii "Renegade says hello from 3 guest threads\n"
good_end:
bad: .ascii "FAILED\n"
bad_end:
    .org 0x2000
// +0 lock, +4 condition, +8 workers done, +12 and +16 event, +24 counter, +32 worker handles
lock_word:
    .org 0x3000
end:

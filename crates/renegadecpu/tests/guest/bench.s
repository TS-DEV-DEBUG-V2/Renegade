// x0 rounds of filling and summing a 4 KiB table at x28, with a call per round.
.text
    mov x20, x0
    mov x21, #0
1:  mov x1, x28
    mov w2, #1024
    bl round
    add x21, x21, x0
    subs x20, x20, #1
    b.ne 1b
    mov x0, x21
    svc #0
round:
    mov w0, #0
2:  eor w3, w2, w0, lsr #3
    str w3, [x1], #4
    ldr w4, [x1, #-4]
    add w0, w0, w4
    subs w2, w2, #1
    b.ne 2b
    ret

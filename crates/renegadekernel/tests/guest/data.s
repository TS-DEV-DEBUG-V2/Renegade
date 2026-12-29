// The code of a small title. Opens its own data through the file service, and prints the 32 bytes where the first file
// starts.
.text
start:
    b main
    .org 0x10
main:
    mrs x19, tpidrro_el0
    mov x0, #0
    adr x1, port
    svc #0x1f                   // connect to the service manager
    cbnz w0, failed
    mov w20, w1
    adr x1, get_service
    bl call
    ldr w20, [x19, #12]
    adr x1, open_data
    bl call
    ldr w20, [x19, #12]
    adr x1, get_size
    bl call
    ldr x21, [x19, #32]
    cmp x21, #0x200
    b.lo failed
    // The buffer of the read is on the stack.
    adr x1, read
    bl copy
    sub sp, sp, #0x40
    mov x2, sp
    str w2, [x19, #12]
    lsr x3, x2, #32
    and w4, w3, #15
    lsr w5, w3, #4
    lsl w4, w4, #28
    orr w4, w4, w5, lsl #2
    str w4, [x19, #16]
    bl send
    mov x0, sp
    mov x1, #32
    svc #0x27
    svc #0x07

copy:
    mov x2, #0
1:  ldr x3, [x1, x2]
    str x3, [x19, x2]
    add x2, x2, #8
    cmp x2, #0x50
    b.ne 1b
    ret

// Sends the message at x1 to the session in w20.
call:
    mov x22, x30
    bl copy
    mov x30, x22
send:
    mov w0, w20
    svc #0x21
    cbnz w0, failed
    ret

failed:
    mov x0, #0
    mov x1, #0
    mov x2, #0
    svc #0x26
    b failed

    .balign 8
port:
    .asciz "sm:"
    .balign 8
get_service:
    .word 4, 10, 0, 0
    .ascii "SFCI"
    .word 0, 1, 0
    .ascii "fsp-srv\0"
    .fill 10, 4, 0
open_data:
    .word 4, 8, 0, 0
    .ascii "SFCI"
    .word 0, 200, 0
    .fill 12, 4, 0
get_size:
    .word 4, 8, 0, 0
    .ascii "SFCI"
    .word 0, 4, 0
    .fill 12, 4, 0
read:
    .word 4 | 1 << 24, 14
    .word 32, 0, 0              // the buffer
    .word 0, 0, 0
    .ascii "SFCI"
    .word 0, 0, 0
    .quad 0x200, 32
    .fill 4, 4, 0

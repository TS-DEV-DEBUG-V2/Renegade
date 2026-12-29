// Whole algorithms with the AES and SHA instructions, against published answers. Ends with svc 0, and x0 holds the
// number of the first wrong check, or 0. The constants of SHA-256 are the cube and square roots of primes.
.arch armv8-a+crypto
.text
.macro check reg, table
    add x27, x27, #1
    adr x9, \table
    ldr q30, [x9]
    cmeq v30.16b, v30.16b, \reg\().16b
    uminv b30, v30.16b
    umov w9, v30.b[0]
    cbz w9, fail
.endm
    mov x27, #0
    // SHA-256 of "abc"
    adr x1, block
    ld1 {v0.16b, v1.16b, v2.16b, v3.16b}, [x1]
    rev32 v0.16b, v0.16b
    rev32 v1.16b, v1.16b
    rev32 v2.16b, v2.16b
    rev32 v3.16b, v3.16b
    adr x2, constants
    adr x3, start256
    ldp q4, q5, [x3]
    mov v6.16b, v4.16b
    mov v7.16b, v5.16b
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v0.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v0.4s, v1.4s
    sha256su1 v0.4s, v2.4s, v3.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v1.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v1.4s, v2.4s
    sha256su1 v1.4s, v3.4s, v0.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v2.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v2.4s, v3.4s
    sha256su1 v2.4s, v0.4s, v1.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v3.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v3.4s, v0.4s
    sha256su1 v3.4s, v1.4s, v2.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v0.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v0.4s, v1.4s
    sha256su1 v0.4s, v2.4s, v3.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v1.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v1.4s, v2.4s
    sha256su1 v1.4s, v3.4s, v0.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v2.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v2.4s, v3.4s
    sha256su1 v2.4s, v0.4s, v1.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v3.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v3.4s, v0.4s
    sha256su1 v3.4s, v1.4s, v2.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v0.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v0.4s, v1.4s
    sha256su1 v0.4s, v2.4s, v3.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v1.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v1.4s, v2.4s
    sha256su1 v1.4s, v3.4s, v0.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v2.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v2.4s, v3.4s
    sha256su1 v2.4s, v0.4s, v1.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v3.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    sha256su0 v3.4s, v0.4s
    sha256su1 v3.4s, v1.4s, v2.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v0.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v1.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v2.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    ldr q16, [x2], #16
    add v16.4s, v16.4s, v3.4s
    mov v17.16b, v4.16b
    sha256h q4, q5, v16.4s
    sha256h2 q5, q17, v16.4s
    add v4.4s, v4.4s, v6.4s
    add v5.4s, v5.4s, v7.4s
    rev32 v4.16b, v4.16b
    rev32 v5.16b, v5.16b
    check v4, answer256
    check v5, answer256 + 16
    // SHA-1 of "abc"
    ld1 {v0.16b, v1.16b, v2.16b, v3.16b}, [x1]
    rev32 v0.16b, v0.16b
    rev32 v1.16b, v1.16b
    rev32 v2.16b, v2.16b
    rev32 v3.16b, v3.16b
    adr x3, start1
    ldr q4, [x3]
    ldr s5, [x3, #16]
    mov v6.16b, v4.16b
    mov v7.16b, v5.16b
    adr x2, constants1
    ld1r {v18.4s}, [x2], #4
    add v16.4s, v18.4s, v0.4s
    sha1h s17, s4
    sha1c q4, s5, v16.4s
    sha1su0 v0.4s, v1.4s, v2.4s
    sha1su1 v0.4s, v3.4s
    add v16.4s, v18.4s, v1.4s
    sha1h s5, s4
    sha1c q4, s17, v16.4s
    sha1su0 v1.4s, v2.4s, v3.4s
    sha1su1 v1.4s, v0.4s
    add v16.4s, v18.4s, v2.4s
    sha1h s17, s4
    sha1c q4, s5, v16.4s
    sha1su0 v2.4s, v3.4s, v0.4s
    sha1su1 v2.4s, v1.4s
    add v16.4s, v18.4s, v3.4s
    sha1h s5, s4
    sha1c q4, s17, v16.4s
    sha1su0 v3.4s, v0.4s, v1.4s
    sha1su1 v3.4s, v2.4s
    add v16.4s, v18.4s, v0.4s
    sha1h s17, s4
    sha1c q4, s5, v16.4s
    sha1su0 v0.4s, v1.4s, v2.4s
    sha1su1 v0.4s, v3.4s
    ld1r {v18.4s}, [x2], #4
    add v16.4s, v18.4s, v1.4s
    sha1h s5, s4
    sha1p q4, s17, v16.4s
    sha1su0 v1.4s, v2.4s, v3.4s
    sha1su1 v1.4s, v0.4s
    add v16.4s, v18.4s, v2.4s
    sha1h s17, s4
    sha1p q4, s5, v16.4s
    sha1su0 v2.4s, v3.4s, v0.4s
    sha1su1 v2.4s, v1.4s
    add v16.4s, v18.4s, v3.4s
    sha1h s5, s4
    sha1p q4, s17, v16.4s
    sha1su0 v3.4s, v0.4s, v1.4s
    sha1su1 v3.4s, v2.4s
    add v16.4s, v18.4s, v0.4s
    sha1h s17, s4
    sha1p q4, s5, v16.4s
    sha1su0 v0.4s, v1.4s, v2.4s
    sha1su1 v0.4s, v3.4s
    add v16.4s, v18.4s, v1.4s
    sha1h s5, s4
    sha1p q4, s17, v16.4s
    sha1su0 v1.4s, v2.4s, v3.4s
    sha1su1 v1.4s, v0.4s
    ld1r {v18.4s}, [x2], #4
    add v16.4s, v18.4s, v2.4s
    sha1h s17, s4
    sha1m q4, s5, v16.4s
    sha1su0 v2.4s, v3.4s, v0.4s
    sha1su1 v2.4s, v1.4s
    add v16.4s, v18.4s, v3.4s
    sha1h s5, s4
    sha1m q4, s17, v16.4s
    sha1su0 v3.4s, v0.4s, v1.4s
    sha1su1 v3.4s, v2.4s
    add v16.4s, v18.4s, v0.4s
    sha1h s17, s4
    sha1m q4, s5, v16.4s
    sha1su0 v0.4s, v1.4s, v2.4s
    sha1su1 v0.4s, v3.4s
    add v16.4s, v18.4s, v1.4s
    sha1h s5, s4
    sha1m q4, s17, v16.4s
    sha1su0 v1.4s, v2.4s, v3.4s
    sha1su1 v1.4s, v0.4s
    add v16.4s, v18.4s, v2.4s
    sha1h s17, s4
    sha1m q4, s5, v16.4s
    sha1su0 v2.4s, v3.4s, v0.4s
    sha1su1 v2.4s, v1.4s
    ld1r {v18.4s}, [x2], #4
    add v16.4s, v18.4s, v3.4s
    sha1h s5, s4
    sha1p q4, s17, v16.4s
    sha1su0 v3.4s, v0.4s, v1.4s
    sha1su1 v3.4s, v2.4s
    add v16.4s, v18.4s, v0.4s
    sha1h s17, s4
    sha1p q4, s5, v16.4s
    add v16.4s, v18.4s, v1.4s
    sha1h s5, s4
    sha1p q4, s17, v16.4s
    add v16.4s, v18.4s, v2.4s
    sha1h s17, s4
    sha1p q4, s5, v16.4s
    add v16.4s, v18.4s, v3.4s
    sha1h s5, s4
    sha1p q4, s17, v16.4s
    add v4.4s, v4.4s, v6.4s
    add v5.4s, v5.4s, v7.4s
    rev32 v4.16b, v4.16b
    rev32 v5.8b, v5.8b
    check v4, answer1
    check v5, answer1 + 16
    // AES-128 there and back, with the keys and texts of FIPS 197
    adr x2, keys
    ld1 {v16.16b, v17.16b, v18.16b, v19.16b}, [x2], #64
    ld1 {v20.16b, v21.16b, v22.16b, v23.16b}, [x2], #64
    ld1 {v24.16b, v25.16b, v26.16b}, [x2]
    adr x3, plain
    ldr q0, [x3]
    aese v0.16b, v16.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v17.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v18.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v19.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v20.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v21.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v22.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v23.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v24.16b
    aesmc v0.16b, v0.16b
    aese v0.16b, v25.16b
    eor v0.16b, v0.16b, v26.16b
    check v0, secret
    aesd v0.16b, v26.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v25.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v24.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v23.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v22.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v21.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v20.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v19.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v18.16b
    aesd v0.16b, v1.16b
    aesimc v0.16b, v0.16b
    aesimc v1.16b, v17.16b
    aesd v0.16b, v1.16b
    eor v0.16b, v0.16b, v16.16b
    check v0, plain
    mov x0, #0
    svc #0
fail:
    mov x0, x27
    svc #0
.balign 16
.balign 16
block:
    .byte 0x61, 0x62, 0x63, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
    .byte 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
    .byte 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
    .byte 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x18
constants:
    .word 0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5
    .word 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174
    .word 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da
    .word 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967
    .word 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85
    .word 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070
    .word 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3
    .word 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
start256:
    .word 0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19
.balign 16
answer256:
    .byte 0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23
    .byte 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad
.balign 16
start1:
    .word 0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0
constants1:
    .word 0x5a827999, 0x6ed9eba1, 0x8f1bbcdc, 0xca62c1d6
.balign 16
answer1:
    .byte 0xa9, 0x99, 0x3e, 0x36, 0x47, 0x06, 0x81, 0x6a, 0xba, 0x3e, 0x25, 0x71, 0x78, 0x50, 0xc2, 0x6c
    .byte 0x9c, 0xd0, 0xd8, 0x9d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
.balign 16
keys:
    .byte 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f
    .byte 0xd6, 0xaa, 0x74, 0xfd, 0xd2, 0xaf, 0x72, 0xfa, 0xda, 0xa6, 0x78, 0xf1, 0xd6, 0xab, 0x76, 0xfe
    .byte 0xb6, 0x92, 0xcf, 0x0b, 0x64, 0x3d, 0xbd, 0xf1, 0xbe, 0x9b, 0xc5, 0x00, 0x68, 0x30, 0xb3, 0xfe
    .byte 0xb6, 0xff, 0x74, 0x4e, 0xd2, 0xc2, 0xc9, 0xbf, 0x6c, 0x59, 0x0c, 0xbf, 0x04, 0x69, 0xbf, 0x41
    .byte 0x47, 0xf7, 0xf7, 0xbc, 0x95, 0x35, 0x3e, 0x03, 0xf9, 0x6c, 0x32, 0xbc, 0xfd, 0x05, 0x8d, 0xfd
    .byte 0x3c, 0xaa, 0xa3, 0xe8, 0xa9, 0x9f, 0x9d, 0xeb, 0x50, 0xf3, 0xaf, 0x57, 0xad, 0xf6, 0x22, 0xaa
    .byte 0x5e, 0x39, 0x0f, 0x7d, 0xf7, 0xa6, 0x92, 0x96, 0xa7, 0x55, 0x3d, 0xc1, 0x0a, 0xa3, 0x1f, 0x6b
    .byte 0x14, 0xf9, 0x70, 0x1a, 0xe3, 0x5f, 0xe2, 0x8c, 0x44, 0x0a, 0xdf, 0x4d, 0x4e, 0xa9, 0xc0, 0x26
    .byte 0x47, 0x43, 0x87, 0x35, 0xa4, 0x1c, 0x65, 0xb9, 0xe0, 0x16, 0xba, 0xf4, 0xae, 0xbf, 0x7a, 0xd2
    .byte 0x54, 0x99, 0x32, 0xd1, 0xf0, 0x85, 0x57, 0x68, 0x10, 0x93, 0xed, 0x9c, 0xbe, 0x2c, 0x97, 0x4e
    .byte 0x13, 0x11, 0x1d, 0x7f, 0xe3, 0x94, 0x4a, 0x17, 0xf3, 0x07, 0xa7, 0x8b, 0x4d, 0x2b, 0x30, 0xc5
.balign 16
plain:
    .byte 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff
.balign 16
secret:
    .byte 0x69, 0xc4, 0xe0, 0xd8, 0x6a, 0x7b, 0x04, 0x30, 0xd8, 0xcd, 0xb7, 0x80, 0x70, 0xb4, 0xc5, 0x5a

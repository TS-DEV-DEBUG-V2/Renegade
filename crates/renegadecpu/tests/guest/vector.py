# ==================================================================================================
#
#   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
#   License: AGPL-v3.0
#
#   File:    crates/renegadecpu/tests/guest/vector.py
#   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
#
#   This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
#   runs on Windows and Linux. All of the console's system software is recreated at a high level,
#   guest code is compiled while it runs, and all graphics go through WebGPU.
#
#   Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
#   of the GNU Affero General Public License, as published by the Free Software Foundation. If you
#   let others use a changed version, also over a network, you have to offer them its source code
#   under the same license.
#
#   Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
#   even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
#   Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.
#
#   Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
#   Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
#   Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.
#
#   SPDX-License-Identifier: AGPL-3.0-only
#
# ==================================================================================================

"""Writes vector.s and vector.txt: instructions, and what they have to compute according to this file.

Every instruction works on v1, v2 (operands) and v3 (old destination, result). The model here is written from the
ARM manual and shares nothing with the emulator. Run it, then tools/assemble.sh on vector.s.
"""
import math, os, random, struct
from fractions import Fraction

random.seed(20261229)
tests = []
SUFFIX = {8: "b", 16: "h", 32: "s", 64: "d"}
M128 = (1 << 128) - 1


def split(v, bits, count=None):
    return [v >> i & ((1 << bits) - 1) for i in range(0, bits * count if count else 128, bits)]


def join(lanes, bits):
    return sum((x & ((1 << bits) - 1)) << (i * bits) for i, x in enumerate(lanes))


def signed(x, bits):
    return x - (1 << bits) if x >> (bits - 1) else x


def number(x, bits, s):
    return signed(x, bits) if s else x


def clamp(x, bits, s):
    low, high = (-(1 << bits - 1), (1 << bits - 1) - 1) if s else (0, (1 << bits) - 1)
    return max(low, min(high, x))


EDGES = {b: [0, 1, (1 << b) - 1, 1 << b - 1, (1 << b - 1) - 1] for b in (8, 16, 32, 64)}


def operand(bits):
    pick = lambda: random.choice(EDGES[bits]) if random.random() < .4 else random.getrandbits(bits)
    return join([pick() for _ in range(128 // bits)], bits)


# Which instructions also have a form for a single lane, by the sizes of lane it knows.
SCALAR = {8: "", 16: "sqdmulh sqrdmulh", 32: "sqdmulh sqrdmulh", 64: """add sub cmeq cmgt cmge cmhi cmhs cmtst cmle cmlt neg
    abs sshl ushl srshl urshl sshr ushr ssra usra srshr urshr srsra ursra shl sli sri"""}
for _n in SCALAR:
    SCALAR[_n] = set(f"{SCALAR[_n]} sqadd uqadd sqsub uqsub sqshl uqshl sqrshl uqrshl sqneg sqabs suqadd usqadd sqshlu".split())
    if _n >= 32:
        SCALAR[_n] |= {f"fcvt{m}{s}" for m in "npmza" for s in "su"} | set("scvtf ucvtf fcmgt fcmge fcmeq fcmle fcmlt".split())
# Instructions that move values between lanes.
ACROSS = set("addp uzp1 uzp2 zip1 zip2 trn1 trn2 ext smaxp umaxp sminp uminp faddp fmaxp fminp fmaxnmp fminnmp rev64 rev32 rev16".split())
WHOLE = {f"{128 // n}{c}": (n, c) for n, c in ((8, "b"), (16, "h"), (32, "s"), (64, "d"))}


def case(text, a, b, d, result):
    """Adds an instruction. One that treats all lanes alike is also tested on half of them, and on one."""
    tests.append((text, a & M128, b & M128, d & M128, result & M128))
    name, operands = text.split(" ", 1)
    kinds = {o.split(".")[1] for o in operands.split(", ") if "." in o and "#" not in o}
    if name in ACROSS or len(kinds) != 1 or operands.count("v") < 2 or not kinds <= WHOLE.keys() or "[" in text:
        return
    t = kinds.pop()
    bits, c = WHOLE[t]
    if bits < 64:
        tests.append((text.replace(f".{t}", f".{64 // bits}{c}"), a & M128, b & M128, d & M128, result & (1 << 64) - 1))
    if name in SCALAR[bits]:
        one = text
        for i in "123":
            one = one.replace(f"v{i}.{t}", f"{c}{i}")
        tests.append((one, a & M128, b & M128, d & M128, result & (1 << bits) - 1))


def arrangement(bits, q):
    return f"{(128 if q else 64) // bits}{SUFFIX[bits]}"


def three(name, f, sizes=(8, 16, 32, 64), rounds=2):
    """f(a, b, old, bits) on every lane."""
    for bits in sizes:
        for q in (0, 1):
            if bits == 64 and not q:
                continue
            for _ in range(rounds):
                a, b, d = operand(bits), operand(bits), operand(bits)
                count = (128 if q else 64) // bits
                t = arrangement(bits, q)
                r = [f(x, y, z, bits) for x, y, z in zip(split(a, bits, count), split(b, bits, count), split(d, bits, count))]
                case(f"{name} v3.{t}, v1.{t}, v2.{t}", a, b, d, join(r, bits))


ones = lambda c: -1 if c else 0
three("add", lambda a, b, d, n: a + b)
three("sub", lambda a, b, d, n: a - b)
three("mul", lambda a, b, d, n: a * b, (8, 16, 32))
three("mla", lambda a, b, d, n: d + a * b, (8, 16, 32))
three("mls", lambda a, b, d, n: d - a * b, (8, 16, 32))
three("cmeq", lambda a, b, d, n: ones(a == b))
three("cmtst", lambda a, b, d, n: ones(a & b))
three("and", lambda a, b, d, n: a & b, (8,))
three("bic", lambda a, b, d, n: a & ~b, (8,))
three("orr", lambda a, b, d, n: a | b, (8,))
three("orn", lambda a, b, d, n: a | ~b, (8,))
three("eor", lambda a, b, d, n: a ^ b, (8,))
three("bsl", lambda a, b, d, n: d & a | ~d & b, (8,))
three("bit", lambda a, b, d, n: a & b | d & ~b, (8,))
three("bif", lambda a, b, d, n: a & ~b | d & b, (8,))


def shift(x, by, bits, rounding):
    if by >= 0:
        return x << by
    return (x + (1 << (-by - 1) if rounding else 0)) >> -by


for s, p in ((True, "s"), (False, "u")):
    N = lambda x, n, s=s: number(x, n, s)
    small = (8, 16, 32)
    three(p + "hadd", lambda a, b, d, n: (N(a, n) + N(b, n)) >> 1, small)
    three(p + "rhadd", lambda a, b, d, n: (N(a, n) + N(b, n) + 1) >> 1, small)
    three(p + "hsub", lambda a, b, d, n: (N(a, n) - N(b, n)) >> 1, small)
    three(p + "qadd", lambda a, b, d, n: clamp(N(a, n) + N(b, n), n, s))
    three(p + "qsub", lambda a, b, d, n: clamp(N(a, n) - N(b, n), n, s))
    three(p + "max", lambda a, b, d, n: max(N(a, n), N(b, n)), small)
    three(p + "min", lambda a, b, d, n: min(N(a, n), N(b, n)), small)
    three(p + "abd", lambda a, b, d, n: abs(N(a, n) - N(b, n)), small)
    three(p + "aba", lambda a, b, d, n: d + abs(N(a, n) - N(b, n)), small)
    three("cmgt" if s else "cmhi", lambda a, b, d, n: ones(N(a, n) > N(b, n)))
    three("cmge" if s else "cmhs", lambda a, b, d, n: ones(N(a, n) >= N(b, n)))
    by = lambda b: signed(b & 255, 8)
    three(p + "shl", lambda a, b, d, n: shift(N(a, n), by(b), n, False), rounds=4)
    three(p + "rshl", lambda a, b, d, n: shift(N(a, n), by(b), n, True), rounds=4)
    three(p + "qshl", lambda a, b, d, n: clamp(shift(N(a, n), by(b), n, False), n, s), rounds=4)
    three(p + "qrshl", lambda a, b, d, n: clamp(shift(N(a, n), by(b), n, True), n, s), rounds=4)
    # widening and narrowing
    for bits in small:
        for q in (0, 1):
            two = "2" if q else ""
            t, wt, count = arrangement(bits, q), arrangement(bits * 2, 1), 64 // bits
            half = lambda v: split(v >> 64 if q else v, bits, count)
            W = bits * 2
            for name, f in {
                "addl": lambda x, y, w, d: x + y, "subl": lambda x, y, w, d: x - y,
                "mull": lambda x, y, w, d: x * y, "mlal": lambda x, y, w, d: d + x * y,
                "mlsl": lambda x, y, w, d: d - x * y, "abdl": lambda x, y, w, d: abs(x - y),
                "abal": lambda x, y, w, d: d + abs(x - y),
            }.items():
                a, b, d = operand(bits), operand(bits), operand(W)
                r = [f(N(x, bits), N(y, bits), 0, z) for x, y, z in zip(half(a), half(b), split(d, W))]
                case(f"{p}{name}{two} v3.{wt}, v1.{t}, v2.{t}", a, b, d, join(r, W))
            for name, sign in (("addw", 1), ("subw", -1)):
                a, b, d = operand(W), operand(bits), operand(W)
                r = [x + sign * N(y, bits) for x, y in zip(split(a, W), half(b))]
                case(f"{p}{name}{two} v3.{wt}, v1.{wt}, v2.{t}", a, b, d, join(r, W))
            amount = random.randrange(bits)
            a, d = operand(bits), operand(W)
            case(f"{p}shll{two} v3.{wt}, v1.{t}, #{amount}", a, 0, d, join([N(x, bits) << amount for x in half(a)], W))
            keep = lambda d, r: (d & (1 << 64) - 1 | r << 64) if q else r
            a, d = operand(W), operand(bits)
            r = join([clamp(number(x, W, s), bits, s) for x in split(a, W)], bits)
            case(f"{p}qxtn{two} v3.{t}, v1.{wt}", a, 0, d, keep(d, r))
            for name, rounding in (("qshrn", False), ("qrshrn", True)):
                amount = random.randrange(1, bits + 1)
                r = join([clamp(shift(number(x, W, s), -amount, W, rounding), bits, s) for x in split(a, W)], bits)
                case(f"{p}{name}{two} v3.{t}, v1.{wt}, #{amount}", a, 0, d, keep(d, r))
    for bits in (8, 16, 32, 64):
        t, count = arrangement(bits, 1), 128 // bits
        for name, f in {
            "shr": lambda x, d, n: x >> n, "sra": lambda x, d, n: d + (x >> n),
            "rshr": lambda x, d, n: shift(x, -n, 0, True), "rsra": lambda x, d, n: d + shift(x, -n, 0, True),
        }.items():
            for amount in (1, bits, random.randrange(1, bits + 1)):
                a, d = operand(bits), operand(bits)
                r = [f(N(x, bits), y, amount) for x, y in zip(split(a, bits), split(d, bits))]
                case(f"{p}{name} v3.{t}, v1.{t}, #{amount}", a, 0, d, join(r, bits))
        amount = random.randrange(bits)
        a = operand(bits)
        case(f"{p}qshl v3.{t}, v1.{t}, #{amount}", a, 0, 0, join([clamp(N(x, bits) << amount, bits, s) for x in split(a, bits)], bits))
    for bits, q in [(bits, q) for bits in small for q in (0, 1)]:
        t, wide_t, count = arrangement(bits, q), arrangement(bits * 2, q), (128 if q else 64) // bits
        a, b, d = operand(bits), operand(bits), operand(bits * 2)
        x, y = [N(v, bits) for v in split(a, bits, count)], [N(v, bits) for v in split(b, bits, count)]
        pairs = [x[i:i + 2] for i in range(0, len(x), 2)] + [y[i:i + 2] for i in range(0, len(y), 2)]
        case(f"{p}maxp v3.{t}, v1.{t}, v2.{t}", a, b, d, join([max(v) for v in pairs], bits))
        case(f"{p}minp v3.{t}, v1.{t}, v2.{t}", a, b, d, join([min(v) for v in pairs], bits))
        sums = [sum(v) for v in pairs[:len(x) // 2]]
        if bits == 32 and not q:
            wide_t = "1d"
        case(f"{p}addlp v3.{wide_t}, v1.{t}", a, b, d, join(sums, bits * 2))
        case(f"{p}adalp v3.{wide_t}, v1.{t}", a, b, d, join([v + w for v, w in zip(sums, split(d, bits * 2))], bits * 2))
        if bits == 32 and not q:
            continue
        case(f"{p}maxv {SUFFIX[bits]}3, v1.{t}", a, b, d, max(x) & (1 << bits) - 1)
        case(f"{p}minv {SUFFIX[bits]}3, v1.{t}", a, b, d, min(x) & (1 << bits) - 1)
        case(f"{p}addlv {SUFFIX[bits * 2]}3, v1.{t}", a, b, d, sum(x) & (1 << bits * 2) - 1)

for bits in (8, 16, 32, 64):
    t, n = arrangement(bits, 1), 128 // bits
    a, b, d = operand(bits), operand(bits), operand(bits)
    x, y, z = split(a, bits), split(b, bits), split(d, bits)
    both = x + y
    def put(name, r):
        case(f"{name} v3.{t}, v1.{t}, v2.{t}", a, b, d, join(r, bits))
        if bits < 64:
            # The same on the low half of each operand.
            h = n // 2
            x, y, two = split(a, bits)[:h], split(b, bits)[:h], range(0, h, 2)
            pairs = [v for pair in zip(x, y) for v in pair]
            r = {
                "addp": lambda: [(x + y)[i] + (x + y)[i + 1] for i in range(0, n, 2)],
                "uzp1": lambda: (x + y)[0::2], "uzp2": lambda: (x + y)[1::2],
                "zip1": lambda: pairs[:h], "zip2": lambda: pairs[h:],
                "trn1": lambda: [v for i in two for v in (x[i], y[i])],
                "trn2": lambda: [v for i in two for v in (x[i + 1], y[i + 1])],
            }[name]()
            half = arrangement(bits, 0)
            case(f"{name} v3.{half}, v1.{half}, v2.{half}", a, b, d, join(r, bits))

    put("addp", [both[i] + both[i + 1] for i in range(0, 2 * n, 2)])
    put("uzp1", both[0::2])
    put("uzp2", both[1::2])
    put("zip1", [v for pair in zip(x, y) for v in pair][:n])
    put("zip2", [v for pair in zip(x, y) for v in pair][n:])
    put("trn1", [v for i in range(0, n, 2) for v in (x[i], y[i])])
    put("trn2", [v for i in range(0, n, 2) for v in (x[i + 1], y[i + 1])])
    one = lambda name, r: case(f"{name} v3.{t}, v1.{t}", a, b, d, join(r, bits))
    s = [signed(v, bits) for v in x]
    one("neg", [-v for v in s])
    one("abs", [abs(v) for v in s])
    one("sqneg", [clamp(-v, bits, True) for v in s])
    one("sqabs", [clamp(abs(v), bits, True) for v in s])
    one("suqadd", [clamp(signed(w, bits) + v, bits, True) for v, w in zip(x, z)])
    one("usqadd", [clamp(w + v, bits, False) for v, w in zip(s, z)])
    for name, f in {"cmgt": lambda v: v > 0, "cmge": lambda v: v >= 0, "cmeq": lambda v: v == 0, "cmle": lambda v: v <= 0, "cmlt": lambda v: v < 0}.items():
        case(f"{name} v3.{t}, v1.{t}, #0", a, b, d, join([ones(f(v)) for v in s], bits))
    if bits < 64:
        one("clz", [bits - v.bit_length() for v in x])
        one("cls", [bits - (v if v >= 0 else ~v).bit_length() - 1 for v in s])
        case(f"rev64 v3.{t}, v1.{t}", a, b, d, join([x[i ^ (64 // bits - 1)] for i in range(n)], bits))
        case(f"addv {SUFFIX[bits]}3, v1.{t}", a, b, d, sum(x) & (1 << bits) - 1)
        if bits < 32:
            case(f"addv {SUFFIX[bits]}3, v1.{arrangement(bits, 0)}", a, b, d, sum(x[:n // 2]) & (1 << bits) - 1)
        w = operand(bits * 2)
        wt, W = arrangement(bits * 2, 1), bits * 2
        lanes = split(w, W)
        narrow = arrangement(bits, 0)
        case(f"xtn v3.{narrow}, v1.{wt}", w, 0, d, join(lanes, bits))
        case(f"sqxtun v3.{narrow}, v1.{wt}", w, 0, d, join([clamp(signed(v, W), bits, False) for v in lanes], bits))
        v2 = operand(W)
        for name, f, r in (("addhn", 1, 0), ("subhn", -1, 0), ("raddhn", 1, 1), ("rsubhn", -1, 1)):
            res = [((p + f * q + (r << bits - 1)) & (1 << W) - 1) >> bits for p, q in zip(lanes, split(v2, W))]
            case(f"{name}2 v3.{t}, v1.{wt}, v2.{wt}", w, v2, d, d & (1 << 64) - 1 | join(res, bits) << 64)
    for amount in (0, bits - 1):
        case(f"shl v3.{t}, v1.{t}, #{amount}", a, b, d, join([v << amount for v in x], bits))
        case(f"sli v3.{t}, v1.{t}, #{amount}", a, b, d, join([v << amount | w & (1 << amount) - 1 for v, w in zip(x, z)], bits))
        case(f"sri v3.{t}, v1.{t}, #{amount + 1}", a, b, d, join([v >> amount + 1 | w & ~(((1 << bits) - 1) >> amount + 1) for v, w in zip(x, z)], bits))
        case(f"sqshlu v3.{t}, v1.{t}, #{amount}", a, b, d, join([clamp(v << amount, bits, False) for v in s], bits))
    i, j = random.randrange(n), random.randrange(n)
    case(f"dup v3.{t}, v1.{SUFFIX[bits]}[{i}]", a, b, d, join([x[i]] * n, bits))
    case(f"dup {SUFFIX[bits]}3, v1.{SUFFIX[bits]}[{i}]", a, b, d, x[i])
    case(f"ins v3.{SUFFIX[bits]}[{j}], v1.{SUFFIX[bits]}[{i}]", a, b, d, join(z[:j] + [x[i]] + z[j + 1:], bits))

for bits, small, q in [(bits, small, q) for bits in (16, 32, 64) for small in (8, 16, 32) if small < bits for q in (0, 1)]:
    a, d = operand(small), operand(small)
    t, count = arrangement(small, q), (128 if q else 64) // small
    v = split(a, small, count)
    case(f"rev{bits} v3.{t}, v1.{t}", a, 0, d, join([v[i ^ bits // small - 1] for i in range(count)], small))
# Narrowing, to the low half or the high one, and of one lane.
for bits in (8, 16, 32):
    W = bits * 2
    for q in (0, 1):
        two, t, wt = "2" if q else "", arrangement(bits, q), arrangement(W, 1)
        for _ in range(3):
            a, b, d = operand(W), operand(W), operand(bits)
            x, amount = split(a, W), random.randrange(1, bits + 1)
            keep = lambda r: d & (1 << 64) - 1 | join(r, bits) << 64 if q else join(r, bits)
            s = [signed(v, W) for v in x]
            for name, f in {
                "shrn": lambda v, s: v >> amount, "rshrn": lambda v, s: shift(v, -amount, 0, True),
                "sqshrun": lambda v, s: clamp(s >> amount, bits, False),
                "sqrshrun": lambda v, s: clamp(shift(s, -amount, 0, True), bits, False),
                "sqshrn": lambda v, s: clamp(s >> amount, bits, True),
                "sqrshrn": lambda v, s: clamp(shift(s, -amount, 0, True), bits, True),
                "uqshrn": lambda v, s: clamp(v >> amount, bits, False),
                "uqrshrn": lambda v, s: clamp(shift(v, -amount, 0, True), bits, False),
            }.items():
                r = [f(v, w) for v, w in zip(x, s)]
                case(f"{name}{two} v3.{t}, v1.{wt}, #{amount}", a, b, d, keep(r))
                if not q and "q" in name:
                    case(f"{name} {SUFFIX[bits]}3, {SUFFIX[W]}1, #{amount}", a, b, d, r[0] & (1 << bits) - 1)
            for name, f in {
                "xtn": lambda v, s: v, "sqxtn": lambda v, s: clamp(s, bits, True),
                "uqxtn": lambda v, s: clamp(v, bits, False), "sqxtun": lambda v, s: clamp(s, bits, False),
            }.items():
                r = [f(v, w) for v, w in zip(x, s)]
                case(f"{name}{two} v3.{t}, v1.{wt}", a, b, d, keep(r))
                if not q and "q" in name:
                    case(f"{name} {SUFFIX[bits]}3, {SUFFIX[W]}1", a, b, d, r[0] & (1 << bits) - 1)
            for name, sign, r in (("addhn", 1, 0), ("subhn", -1, 0), ("raddhn", 1, 1), ("rsubhn", -1, 1)):
                r = [((v + sign * w + (r << bits - 1)) & (1 << W) - 1) >> bits for v, w in zip(x, split(b, W))]
                case(f"{name}{two} v3.{t}, v1.{wt}, v2.{wt}", a, b, d, keep(r))
        a, d = operand(bits), operand(bits)
        half = split(a, bits)[64 // bits * q:][:64 // bits]
        case(f"shll{two} v3.{wt}, v1.{t}, #{bits}", a, 0, d, join([v << bits for v in half], W))
a, b, d = operand(8), operand(8), operand(8)
x, y, z = split(a, 8), split(b, 8), split(d, 8)
case("ext v3.16b, v1.16b, v2.16b, #5", a, b, d, join((x + y)[5:21], 8))
case("ext v3.8b, v1.8b, v2.8b, #3", a, b, d, join((x[:8] + y[:8])[3:11], 8))
case("rev16 v3.16b, v1.16b", a, b, d, join([x[i ^ 1] for i in range(16)], 8))
case("rev32 v3.8h, v1.8h", a, b, d, join([split(a, 16)[i ^ 1] for i in range(8)], 16))
case("cnt v3.16b, v1.16b", a, b, d, join([bin(v).count("1") for v in x], 8))
case("mvn v3.16b, v1.16b", a, b, d, ~a)
case("rbit v3.16b, v1.16b", a, b, d, join([int(f"{v:08b}"[::-1], 2) for v in x], 8))
index = join([random.randrange(40) for _ in range(16)], 8)
pick = split(index, 8)
case("tbl v3.16b, {v1.16b}, v2.16b", a, index, d, join([x[i] if i < 16 else 0 for i in pick], 8))
case("tbx v3.16b, {v1.16b}, v2.16b", a, index, d, join([x[i] if i < 16 else w for i, w in zip(pick, z)], 8))
case("tbl v3.16b, {v1.16b, v2.16b}, v2.16b", a, index, d, join([(x + pick)[i] if i < 32 else 0 for i in pick], 8))
clmul = lambda p, q: __import__("functools").reduce(lambda r, i: r ^ (p << i if q >> i & 1 else 0), range(64), 0)
case("pmul v3.16b, v1.16b, v2.16b", a, b, d, join([clmul(p, q) for p, q in zip(x, y)], 8))
case("pmull v3.8h, v1.8b, v2.8b", a, b, d, join([clmul(p, q) for p, q in zip(x[:8], y)], 16))
# Every product with one lane.
for bits, q in [(bits, q) for bits in (16, 32) for q in (0, 1)]:
    W, count, h = bits * 2, (128 if q else 64) // bits, 64 // bits
    t, wt, c, two = arrangement(bits, q), arrangement(W, 1), SUFFIX[bits], "2" if q else ""
    for i in range(128 // bits):
        a, b, d = operand(bits), operand(bits), operand(bits)
        s, w = ([signed(v, bits) for v in split(k, bits)] for k in (a, d))
        m = signed(split(b, bits)[i], bits)
        high = lambda p, r: clamp((2 * p * m + (r << bits - 1)) >> bits, bits, True)
        for name, f in {
            "mul": lambda p, o: p * m, "mla": lambda p, o: o + p * m, "mls": lambda p, o: o - p * m,
            "sqdmulh": lambda p, o: high(p, 0), "sqrdmulh": lambda p, o: high(p, 1),
        }.items():
            r = [f(p, o) for p, o in zip(s, w)]
            case(f"{name} v3.{t}, v1.{t}, v2.{c}[{i}]", a, b, d, join(r[:count], bits))
            if name.startswith("sq"):
                case(f"{name} {c}3, {c}1, v2.{c}[{i}]", a, b, d, r[0] & (1 << bits) - 1)
        for p in "su":
            part = [number(v, bits, p == "s") for v in split(a, bits)][h * q:][:h]
            k = number(split(b, bits)[i], bits, p == "s")
            old = split(d, W)
            for name, f in {
                "mull": lambda v, o: v * k, "mlal": lambda v, o: o + v * k, "mlsl": lambda v, o: o - v * k,
            }.items():
                r = [f(v, o) for v, o in zip(part, old)]
                case(f"{p}{name}{two} v3.{wt}, v1.{t}, v2.{c}[{i}]", a, b, d, join(r, W))
        part, old = s[h * q:][:h], [signed(v, W) for v in split(d, W)]
        for name, f in {
            "sqdmull": lambda v, k, o: clamp(2 * v * k, W, True),
            "sqdmlal": lambda v, k, o: clamp(o + clamp(2 * v * k, W, True), W, True),
            "sqdmlsl": lambda v, k, o: clamp(o - clamp(2 * v * k, W, True), W, True),
        }.items():
            case(f"{name}{two} v3.{wt}, v1.{t}, v2.{c}[{i}]", a, b, d, join([f(v, m, o) for v, o in zip(part, old)], W))
            others = [signed(v, bits) for v in split(b, bits)][h * q:]
            case(f"{name}{two} v3.{wt}, v1.{t}, v2.{t}", a, b, d, join([f(v, k, o) for v, k, o in zip(part, others, old)], W))
            if not q:
                case(f"{name} {SUFFIX[W]}3, {c}1, {c}2", a, b, d, f(s[0], others[0], old[0]) & (1 << W) - 1)
# Tables of up to three registers, as the third is also the destination.
for name, count, q in [(name, count, q) for name in ("tbl", "tbx") for count in (1, 2, 3) for q in (0, 1)]:
    a, b, d = operand(8), join([random.randrange(20 * count) for _ in range(16)], 8), operand(8)
    table = (split(a, 8) + split(b, 8) + split(d, 8))[:16 * count]
    old = split(d, 8) if name == "tbx" else [0] * 16
    r = [table[i] if i < len(table) else o for i, o in zip(split(b, 8), old)][:16 if q else 8]
    registers = ", ".join(f"v{i + 1}.16b" for i in range(count))
    case(f"{name} v3.{arrangement(8, q)}, {{{registers}}}, v2.{arrangement(8, q)}", a, b, d, join(r, 8))
for name, f in {"cnt": lambda v: bin(v).count("1"), "mvn": lambda v: ~v, "rbit": lambda v: int(f"{v:08b}"[::-1], 2)}.items():
    a, d = operand(8), operand(8)
    case(f"{name} v3.16b, v1.16b", a, 0, d, join([f(v) for v in split(a, 8)], 8))
# Between lanes and general registers. The harness puts the low half of v1 in x1, and looks at x3 where that is the result.
for bits in (8, 16, 32, 64):
    r, c = "x" if bits == 64 else "w", SUFFIX[bits]
    a, d = operand(bits), operand(bits)
    x, z = split(a, bits), split(d, bits)
    for q in (0, 1):
        if bits < 64 or q:
            t = arrangement(bits, q)
            count = (128 if q else 64) // bits
            case(f"dup v3.{t}, {r}1", a, 0, d, join([x[0]] * count, bits))
            i = random.randrange(128 // bits)
            case(f"dup v3.{t}, v1.{c}[{i}]", a, 0, d, join([x[i]] * count, bits))
    for i in range(128 // bits):
        case(f"ins v3.{c}[{i}], {r}1", a, 0, d, join(z[:i] + [x[0]] + z[i + 1:], bits))
        case(f"umov {r}3, v1.{c}[{i}]", a, 0, d, x[i])
        if bits < 32:
            case(f"smov w3, v1.{c}[{i}]", a, 0, d, signed(x[i], bits) & (1 << 32) - 1)
        if bits < 64:
            case(f"smov x3, v1.{c}[{i}]", a, 0, d, signed(x[i], bits) & (1 << 64) - 1)
a, b, d = operand(64), operand(64), operand(64)
case("fmov x3, v1.d[1]", a, 0, d, a >> 64)
case("fmov v3.d[1], x1", a, 0, d, d & (1 << 64) - 1 | a << 64)
case("fmov d3, x1", a, 0, d, a & (1 << 64) - 1)
case("fmov s3, w1", a, 0, d, a & (1 << 32) - 1)
case("fmov x3, d1", a, 0, d, a & (1 << 64) - 1)
case("fmov w3, s1", a, 0, d, a & (1 << 32) - 1)
case("addp d3, v1.2d", a, 0, d, sum(split(a, 64)) & (1 << 64) - 1)

for bits in (16, 32):
    t, W = arrangement(bits, 1), bits * 2
    for _ in range(3):
        a, b, d = operand(bits), operand(bits), operand(bits)
        s, u, w = ([signed(v, bits) for v in split(k, bits)] for k in (a, b, d))
        i = random.randrange(128 // bits)
        e = f"v2.{SUFFIX[bits]}[{i}]"
        high = lambda p, q, r: clamp((2 * p * q + (r << bits - 1)) >> bits, bits, True)
        case(f"sqdmulh v3.{t}, v1.{t}, v2.{t}", a, b, d, join([high(p, q, 0) for p, q in zip(s, u)], bits))
        case(f"sqrdmulh v3.{t}, v1.{t}, v2.{t}", a, b, d, join([high(p, q, 1) for p, q in zip(s, u)], bits))
        case(f"sqrdmulh v3.{t}, v1.{t}, {e}", a, b, d, join([high(p, u[i], 1) for p in s], bits))
        case(f"mul v3.{t}, v1.{t}, {e}", a, b, d, join([p * u[i] for p in s], bits))
        case(f"mla v3.{t}, v1.{t}, {e}", a, b, d, join([r + p * u[i] for p, r in zip(s, w)], bits))
        h, wt, half = 64 // bits, arrangement(W, 1), arrangement(bits, 0)
        old = [signed(v, W) for v in split(d, W)]
        case(f"smull v3.{wt}, v1.{half}, {e}", a, b, d, join([p * u[i] for p in s[:h]], W))
        case(f"umlal2 v3.{wt}, v1.{t}, {e}", a, b, d, join([o + (p % (1 << bits)) * (u[i] % (1 << bits)) for p, o in zip(s[h:], old)], W))
        dbl = lambda p, q: clamp(2 * p * q, W, True)
        case(f"sqdmull v3.{wt}, v1.{half}, v2.{half}", a, b, d, join([dbl(p, q) for p, q in zip(s, u[:h])], W))
        case(f"sqdmlal v3.{wt}, v1.{half}, v2.{half}", a, b, d, join([clamp(o + dbl(p, q), W, True) for p, q, o in zip(s, u, old)], W))
        case(f"sqdmlsl v3.{wt}, v1.{half}, {e}", a, b, d, join([clamp(o - dbl(p, u[i]), W, True) for p, o in zip(s, old)], W))

d = operand(8)
rep = lambda v, bits, q=1: join([v] * ((128 if q else 64) // bits), bits)
case("movi v3.4s, #0xab, lsl #16", 0, 0, d, rep(0xab0000, 32))
case("movi v3.4s, #0xab, msl #8", 0, 0, d, rep(0xabff, 32))
case("mvni v3.8h, #0x12, lsl #8", 0, 0, d, ~rep(0x1200, 16))
case("movi v3.8b, #0x5a", 0, 0, d, rep(0x5a, 8, 0))
case("movi v3.2d, #0xff00ff0000ffff00", 0, 0, d, rep(0xff00ff0000ffff00, 64))
for name in ("movi", "mvni", "orr", "bic"):
    result = {"movi": lambda d, v: v, "mvni": lambda d, v: ~v, "orr": lambda d, v: d | v, "bic": lambda d, v: d & ~v}[name]
    forms = [(bits, f"lsl #{s}", lambda i, s=s: i << s) for bits in (16, 32) for s in range(0, bits, 8)]
    if name in ("movi", "mvni"):
        forms += [(32, f"msl #{s}", lambda i, s=s: i << s | (1 << s) - 1) for s in (8, 16)]
    for bits, shift, value in forms:
        for count in (64 // bits, 128 // bits):
            i, d = random.getrandbits(8), random.getrandbits(128)
            whole = (1 << bits * count) - 1
            case(f"{name} v3.{count}{SUFFIX[bits]}, #{i:#x}, {shift}", 0, 0, d, result(d, rep(value(i), bits)) & whole)
case("orr v3.4s, #0x81, lsl #24", 0, 0, d, d | rep(0x81000000, 32))
case("bic v3.8h, #0x81", 0, 0, d, d & ~rep(0x81, 16))

# Floating point. NaNs come out of ARM as the first NaN operand, or as the positive default NaN.
FMT = {32: ("<f", "<I", 23), 64: ("<d", "<Q", 52), 16: ("<e", "<H", 10)}
f2b = lambda x, n: struct.unpack(FMT[n][1], struct.pack(FMT[n][0], x))[0]
b2f = lambda b, n: struct.unpack(FMT[n][0], struct.pack(FMT[n][1], b))[0]
DEFAULT = {32: 0x7fc00000, 64: 0x7ff8 << 48}
inf = math.inf


def rounded(q, n, zero=0.0):
    """An exact fraction as the nearest float, ties to even."""
    if q == 0:
        return f2b(zero, n)
    mantissa, bias = FMT[n][2], (1 << (n - FMT[n][2] - 2)) - 1
    sign, q = q < 0, abs(q)
    e = q.numerator.bit_length() - q.denominator.bit_length()
    if Fraction(2) ** e > q:
        e -= 1
    e = max(e, 1 - bias)
    m = round(q / Fraction(2) ** (e - mantissa))
    if m >= 2 << mantissa:
        m, e = m >> 1, e + 1
    if e > bias:
        r = ((2 * bias + 1) << mantissa)
    elif m < 1 << mantissa:
        r = m
    else:
        r = (e + bias << mantissa) + m - (1 << mantissa)
    return r | sign << n - 1


def nan(n, *ops):
    exp = (1 << n - 1) - (1 << FMT[n][2])
    is_nan = [v for v in ops if v & (1 << n - 1) - 1 > exp]
    quiet = 1 << FMT[n][2] - 1
    first = [v for v in is_nan if not v & quiet] + is_nan
    return first[0] | quiet if first else None


def fp(n, special, exact):
    """Wraps an operation: NaNs, then infinities and zeros through Python floats, then exact arithmetic."""
    def run(*ops):
        k = nan(n, *ops)
        if k is not None:
            return k
        x = [b2f(v, n) for v in ops]
        if any(math.isinf(v) for v in x) or (r := exact(*map(Fraction, x))) is None or r == 0:
            r = special(*x)
            return DEFAULT[n] if math.isnan(r) else f2b(r, n)
        return rounded(r, n)
    return run


def div(a, b):
    if b:
        return a / b
    return math.nan if a == 0 or math.isnan(a) else math.copysign(inf, a) * math.copysign(1, b)


SPECIAL = {n: [f2b(v, n) for v in (0.0, -0.0, 1.0, -1.0, inf, -inf, 0.5, 2.5, -2.5, 3.5, 1e9, -1e9, 1e30)] + [DEFAULT[n], DEFAULT[n] | 5 | 1 << n - 1, 1 if n == 32 else 3] for n in (32, 64)}
SPECIAL[32].append(0x7f800001)


def floats(n):
    def pick():
        if random.random() < .45:
            return random.choice(SPECIAL[n])
        return f2b(random.uniform(-1, 1) * 2 ** random.randrange(-20, 34), n)
    return join([pick() for _ in range(128 // n)], n)


def fmax(sign, numeric):
    def make(n):
        def run(a, b):
            if numeric:
                quiet = 1 << FMT[n][2] - 1
                an, bn = nan(n, a), nan(n, b)
                if an == a and bn is None:
                    return b
                if bn == b and an is None:
                    return a
            if nan(n, a, b) is not None:
                return nan(n, a, b)
            x, y = b2f(a, n), b2f(b, n)
            if x == y:
                return a & b if sign > 0 else a | b
            return a if (x > y) == (sign > 0) else b
        return run
    return make


mulx = lambda n: lambda a, b: f2b(math.copysign(2, b2f(a, n)) * math.copysign(1, b2f(b, n)), n) if {abs(b2f(a, n)), abs(b2f(b, n))} == {0.0, inf} else MUL(n)(a, b)
ADD = lambda n: fp(n, lambda a, b: a + b, lambda a, b: a + b)
SUB = lambda n: fp(n, lambda a, b: a - b, lambda a, b: a - b)
MUL = lambda n: fp(n, lambda a, b: a * b, lambda a, b: a * b)
DIV = lambda n: fp(n, div, lambda a, b: a / b if b else None)
ABD = lambda n: lambda a, b: SUB(n)(a, b) & (1 << n - 1) - 1 if nan(n, a, b) is None and SUB(n)(a, b) != DEFAULT[n] else SUB(n)(a, b)
compare = lambda f: lambda n: lambda a, b: ones(f(b2f(a, n), b2f(b, n)))
BINARY = {
    "fadd": ADD, "fsub": SUB, "fmul": MUL, "fdiv": DIV, "fabd": ABD, "fmulx": mulx,
    "fmax": fmax(1, 0), "fmin": fmax(-1, 0), "fmaxnm": fmax(1, 1), "fminnm": fmax(-1, 1),
    "fcmeq": compare(lambda a, b: a == b), "fcmge": compare(lambda a, b: a >= b), "fcmgt": compare(lambda a, b: a > b),
    "facge": compare(lambda a, b: abs(a) >= abs(b)), "facgt": compare(lambda a, b: abs(a) > abs(b)),
}
for name, make in BINARY.items():
    for n in (32, 64):
        for _ in range(8):
            a, b, d = floats(n), floats(n), floats(n)
            x, y = split(a, n), split(b, n)
            t = arrangement(n, 1)
            case(f"{name} v3.{t}, v1.{t}, v2.{t}", a, b, d, join([make(n)(p, q) for p, q in zip(x, y)], n))
            c = SUFFIX[n]
            case(f"{name} {c}3, {c}1, {c}2", a, b, d, make(n)(x[0], y[0]) & (1 << n) - 1)
            if name in ("fadd", "fmax", "fminnm"):
                both = x + y
                r = [make(n)(both[i], both[i + 1]) for i in range(0, len(both), 2)]
                case(f"{name}p v3.{t}, v1.{t}, v2.{t}", a, b, d, join(r, n))


def root_of(v, n):
    if nan(n, v) is not None:
        return nan(n, v)
    f = b2f(v, n)
    return DEFAULT[n] if f < 0 else f2b(math.sqrt(f), n)


def fma(n, a, b, c):
    """a + b * c"""
    x, y = abs(b2f(b, n)), abs(b2f(c, n))
    quiet = 1 << FMT[n][2] - 1
    if {x, y} == {0.0, inf} and nan(n, a) is not None and a & quiet:
        return DEFAULT[n]
    return fp(n, lambda a, b, c: a + b * c, lambda a, b, c: a + b * c)(a, b, c)


for n in (32, 64):
    c, t, neg = SUFFIX[n], arrangement(n, 1), 1 << n - 1
    for _ in range(12):
        a, b, d = floats(n), floats(n), floats(n)
        x, y, z = split(a, n), split(b, n), split(d, n)
        case(f"fmla v3.{t}, v1.{t}, v2.{t}", a, b, d, join([fma(n, w, p, q) for p, q, w in zip(x, y, z)], n))
        case(f"fmls v3.{t}, v1.{t}, v2.{t}", a, b, d, join([fma(n, w, p ^ neg, q) for p, q, w in zip(x, y, z)], n))
        case(f"fmla v3.{t}, v1.{t}, v2.{c}[1]", a, b, d, join([fma(n, w, p, y[1]) for p, w in zip(x, z)], n))
        case(f"fmul v3.{t}, v1.{t}, v2.{c}[1]", a, b, d, join([MUL(n)(p, y[1]) for p in x], n))
        case(f"fmadd {c}3, {c}1, {c}2, {c}3", a, b, d, fma(n, z[0], x[0], y[0]))
        case(f"fmsub {c}3, {c}1, {c}2, {c}3", a, b, d, fma(n, z[0], x[0] ^ neg, y[0]))
        case(f"fnmadd {c}3, {c}1, {c}2, {c}3", a, b, d, fma(n, z[0] ^ neg, x[0] ^ neg, y[0]))
        case(f"fnmsub {c}3, {c}1, {c}2, {c}3", a, b, d, fma(n, z[0] ^ neg, x[0], y[0]))
        case(f"fneg v3.{t}, v1.{t}", a, b, d, join([p ^ neg for p in x], n))
        case(f"fabs {c}3, {c}1", a, b, d, x[0] & neg - 1)

        def root(v):
            if nan(n, v) is not None:
                return nan(n, v)
            f = b2f(v, n)
            return DEFAULT[n] if f < 0 else f2b(math.sqrt(f), n)
        case(f"fsqrt v3.{t}, v1.{t}", a, b, d, join([root(p) for p in x], n))
        away = lambda f: math.floor(abs(f) + Fraction(1, 2)) * (1 if f > 0 else -1)
        MODES = {"n": round, "p": math.ceil, "m": math.floor, "z": math.trunc, "a": lambda f: away(f)}
        for mode, f in MODES.items():
            def integral(v):
                if nan(n, v) is not None:
                    return nan(n, v)
                k = b2f(v, n)
                return v if math.isinf(k) else f2b(math.copysign(float(f(Fraction(k))), k), n)

            def convert(v, bits, s):
                k = b2f(v, n)
                if math.isnan(k):
                    return 0
                if math.isinf(k):
                    k = math.copysign(1e300, k)
                return clamp(f(Fraction(k)), bits, s)
            case(f"frint{mode} v3.{t}, v1.{t}", a, b, d, join([integral(p) for p in x], n))
            case(f"fcvt{mode}s v3.{t}, v1.{t}", a, b, d, join([convert(p, n, True) for p in x], n))
            case(f"fcvt{mode}u v3.{t}, v1.{t}", a, b, d, join([convert(p, n, False) for p in x], n))
        fixed = lambda v, s: 0 if nan(n, v) is not None else clamp(math.trunc(Fraction(max(-1e300, min(1e300, b2f(v, n)))) * 128), n, s)
        case(f"fcvtzs v3.{t}, v1.{t}, #7", a, b, d, join([fixed(p, True) for p in x], n))
        i = operand(n)
        k = split(i, n)
        case(f"scvtf v3.{t}, v1.{t}", i, b, d, join([rounded(Fraction(signed(p, n)), n) for p in k], n))
        case(f"ucvtf v3.{t}, v1.{t}", i, b, d, join([rounded(Fraction(p), n) for p in k], n))
        case(f"scvtf v3.{t}, v1.{t}, #9", i, b, d, join([rounded(Fraction(signed(p, n), 512), n) for p in k], n))
        for name, f in {"fcmgt": lambda v: v > 0, "fcmge": lambda v: v >= 0, "fcmeq": lambda v: v == 0, "fcmle": lambda v: v <= 0, "fcmlt": lambda v: v < 0}.items():
            case(f"{name} v3.{t}, v1.{t}, #0.0", a, b, d, join([ones(f(b2f(p, n))) for p in x], n))


# Floats one at a time, across lanes, with one lane, and to and from general registers.
for n in (32, 64):
    c, neg = SUFFIX[n], 1 << n - 1
    low = (1 << n) - 1
    for _ in range(12):
        a, b, d = floats(n), floats(n), floats(n)
        x, y, z = split(a, n), split(b, n), split(d, n)
        case(f"fnmul {c}3, {c}1, {c}2", a, b, d, (lambda r: r ^ neg)(MUL(n)(x[0], y[0])))
        case(f"fsqrt {c}3, {c}1", a, b, d, root_of(x[0], n))
        case(f"fneg {c}3, {c}1", a, b, d, x[0] ^ neg)
        case(f"fmov {c}3, {c}1", a, b, d, x[0])
        case(f"fcsel {c}3, {c}1, {c}2, eq", a, b, d, y[0])
        case(f"fcsel {c}3, {c}1, {c}2, ne", a, b, d, x[0])
        for name in ("fadd", "fmax", "fmin", "fmaxnm", "fminnm"):
            case(f"{name}p {c}3, v1.2{c}", a, b, d, BINARY[name](n)(x[0], x[1]))
            for t in ("2s", "4s") if n == 32 else ("2d",):
                both = x[:int(t[0])] + y[:int(t[0])]
                r = [BINARY[name](n)(both[i], both[i + 1]) for i in range(0, len(both), 2)]
                case(f"{name}p v3.{t}, v1.{t}, v2.{t}", a, b, d, join(r, n))
            if n == 32 and name != "fadd":
                f = BINARY[name](n)
                case(f"{name}v s3, v1.4s", a, b, d, f(f(x[0], x[1]), f(x[2], x[3])))
        for i in range(128 // n):
            for name, f in {
                "fmul": lambda p, o: MUL(n)(p, y[i]), "fmulx": lambda p, o: mulx(n)(p, y[i]),
                "fmla": lambda p, o: fma(n, o, p, y[i]), "fmls": lambda p, o: fma(n, o, p ^ neg, y[i]),
            }.items():
                r = [f(p, o) for p, o in zip(x, z)]
                for t in ("2s", "4s") if n == 32 else ("2d",):
                    case(f"{name} v3.{t}, v1.{t}, v2.{c}[{i}]", a, b, d, join(r[:int(t[0])], n))
                case(f"{name} {c}3, {c}1, v2.{c}[{i}]", a, b, d, r[0])
        p, q = b2f(x[0], n), b2f(y[0], n)
        # NZCV
        flags = lambda p, q: 3 if math.isnan(p) or math.isnan(q) else 6 if p == q else 8 if p < q else 2
        case(f"fcmp {c}1, {c}2", a, b, d, flags(p, q))
        case(f"fcmpe {c}1, {c}2", a, b, d, flags(p, q))
        case(f"fcmp {c}1, #0.0", a, b, d, flags(p, 0))
        case(f"fcmpe {c}1, #0.0", a, b, d, flags(p, 0))
        case(f"fccmp {c}1, {c}2, #5, ne", a, b, d, flags(p, q))
        case(f"fccmp {c}1, {c}2, #5, eq", a, b, d, 5)
        away = lambda f: math.floor(abs(f) + Fraction(1, 2)) * (1 if f > 0 else -1)
        for mode, f in {"n": round, "p": math.ceil, "m": math.floor, "z": math.trunc, "a": away, "i": round, "x": round}.items():
            r = nan(n, x[0]) if math.isnan(p) else x[0] if math.isinf(p) else f2b(math.copysign(float(f(Fraction(p))), p), n)
            case(f"frint{mode} {c}3, {c}1", a, b, d, r)
            for bits, g in ((32, "w"), (64, "x")):
                for s, sign in (("s", True), ("u", False)):
                    whole = lambda scale: 0 if math.isnan(p) else clamp(f(Fraction(max(-1e300, min(1e300, p))) * scale), bits, sign)
                    if mode in "npmza":
                        case(f"fcvt{mode}{s} {g}3, {c}1", a, b, d, whole(1) & (1 << bits) - 1)
                    if mode == "z":
                        k = random.randrange(1, bits + 1)
                        case(f"fcvtz{s} {g}3, {c}1, #{k}", a, b, d, whole(1 << k) & (1 << bits) - 1)
        a = operand(64)
        for bits, g in ((32, "w"), (64, "x")):
            for s in "su":
                v, k = number(a & (1 << bits) - 1, bits, s == "s"), random.randrange(1, bits + 1)
                case(f"{s}cvtf {c}3, {g}1", a, b, d, rounded(Fraction(v), n))
                case(f"{s}cvtf {c}3, {g}1, #{k}", a, b, d, rounded(Fraction(v, 1 << k), n))


def resize(v, n, to):
    """FCVT between precisions."""
    if nan(n, v) is not None:
        m, k = FMT[n][2], FMT[to][2]
        fraction = v & (1 << m) - 1 | 1 << m - 1
        fraction = fraction << k - m if k > m else fraction >> m - k
        return (v >> n - 1) << to - 1 | ((1 << to - 1 - k) - 1) << k | fraction
    f = b2f(v, n)
    return f2b(f, to) if math.isinf(f) or f == 0 else rounded(Fraction(f), to)


for _ in range(12):
    a, d = floats(32), floats(32)
    x = split(a, 32)
    case("fcvt d3, s1", a, 0, d, resize(x[0], 32, 64))
    case("fcvt h3, s1", a, 0, d, resize(x[0], 32, 16))
    case("fcvtl v3.2d, v1.2s", a, 0, d, join([resize(v, 32, 64) for v in x[:2]], 64))
    case("fcvtl2 v3.2d, v1.4s", a, 0, d, join([resize(v, 32, 64) for v in x[2:]], 64))
    case("fcvtn v3.4h, v1.4s", a, 0, d, join([resize(v, 32, 16) for v in x], 16))
    a = floats(64)
    x = split(a, 64)
    case("fcvt s3, d1", a, 0, d, resize(x[0], 64, 32))
    case("fcvtn v3.2s, v1.2d", a, 0, d, join([resize(v, 64, 32) for v in x], 32))
    case("fcvtn2 v3.4s, v1.2d", a, 0, d, d & (1 << 64) - 1 | join([resize(v, 64, 32) for v in x], 32) << 64)
    a = operand(16)
    x = split(a, 16)
    case("fcvt s3, h1", a, 0, d, resize(x[0], 16, 32))
    case("fcvtl v3.4s, v1.4h", a, 0, d, join([resize(v, 16, 32) for v in x[:4]], 32))
case("fmov v3.4s, #-1.9375", 0, 0, d, rep(f2b(-1.9375, 32), 32))
case("fmov d3, #0.125", 0, 0, d, f2b(0.125, 64))
case("fmov s3, #31.0", 0, 0, d, f2b(31.0, 32))
# Values given in the ARM manual's estimate tables: 1.0 gives 511/512 for both.
case("frecpe s3, s1", f2b(1.0, 32), 0, d, f2b(511 / 512, 32))
case("frsqrte d3, d1", f2b(1.0, 64), 0, d, f2b(511 / 512, 64))
case("frecps s3, s1, s2", f2b(1.5, 32), f2b(0.5, 32), d, f2b(1.25, 32))
case("frsqrts d3, d1, d2", f2b(1.5, 64), f2b(0.5, 64), d, f2b(1.125, 64))

here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(here, "vector.s"), "w", newline="\n") as f:
    f.write("// Made by vector.py.\n.arch armv8-a+crypto\n.text\n" + "".join(f"    {t[0]}\n" for t in tests))
with open(os.path.join(here, "vector.txt"), "w", newline="\n") as f:
    f.write("".join(f"{t[1]:032x} {t[2]:032x} {t[3]:032x} {t[4]:032x} {t[0]}\n" for t in tests))
print(len(tests), "instructions")

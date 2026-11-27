"""Makes edge2.dex from edge.dex (Edge.smali and Ann.smali assembled, see Asm.java):
the second packed and sparse switches of `sw` name the first ones' payloads (the
assembler refuses that), the fifth switch is made a `const` (its payload then named by
none), a `const/4` an opcode of no version, `arr`'s first fill-array-data names the nop
before its payload, and the third instance field a duplicate of the second.

python patch_shared.py <edge.dex> <edge2.dex>
"""
import struct
import sys

d = bytearray(open(sys.argv[1], "rb").read())


def u16(o):
    return struct.unpack_from("<H", d, o)[0]


def u32(o):
    return struct.unpack_from("<I", d, o)[0]


def uleb(o):
    r = s = 0
    st = o
    while True:
        b = d[o]
        o += 1
        r |= (b & 0x7F) << s
        s += 7
        if b < 0x80:
            return r, o, st


def string(i):
    _, o, _ = uleb(u32(u32(0x3C) + i * 4))
    return d[o:d.index(0, o)].decode()


def type_name(i):
    return string(u32(u32(0x44) + i * 4))


def method_name(i):
    return string(u32(u32(0x5C) + i * 8 + 4))


for k in range(u32(0x60)):
    c = u32(0x64) + k * 32
    if type_name(u32(c)) != "Le/Edge;":
        continue
    o = u32(c + 24)
    sf, o, _ = uleb(o)
    inf, o, _ = uleb(o)
    dm, o, _ = uleb(o)
    vm, o, _ = uleb(o)
    for _ in range(sf):
        _, o, _ = uleb(o)
        _, o, _ = uleb(o)
    for j in range(inf):
        _, o, st = uleb(o)
        _, o, _ = uleb(o)
        if j == 2:
            assert d[st] < 0x80
            d[st] = 0
    codes = {}
    idx = 0
    for j in range(dm + vm):
        if j == dm:
            idx = 0
        diff, o, _ = uleb(o)
        _, o, _ = uleb(o)
        code, o, _ = uleb(o)
        idx += diff
        codes[method_name(idx)] = code

    ins = codes["sw"] + 16
    unit = lambda at: u16(ins + at * 2)
    assert [unit(a) & 0xFF for a in (0, 3, 6, 9, 12, 15)] == [0x2B, 0x2B, 0x2C, 0x2C, 0x2B, 0x12]
    struct.pack_into("<i", d, ins + 3 * 2 + 2, struct.unpack_from("<i", d, ins + 2)[0] - 3)
    struct.pack_into("<i", d, ins + 9 * 2 + 2, struct.unpack_from("<i", d, ins + 6 * 2 + 2)[0] - 3)
    struct.pack_into("<H", d, ins + 12 * 2, (unit(12) & 0xFF00) | 0x14)
    struct.pack_into("<H", d, ins + 15 * 2, 0x003E)

    ains = codes["arr"] + 16
    for at in range(u32(codes["arr"] + 12)):
        if u16(ains + at * 2) & 0xFF == 0x26:
            t = struct.unpack_from("<i", d, ains + at * 2 + 2)[0]
            assert u16(ains + (at + t - 1) * 2) == 0
            struct.pack_into("<i", d, ains + at * 2 + 2, t - 1)
            break

open(sys.argv[2], "wb").write(d)

"""Makes edge3.dex from edge.dex: the fourth direct method of `Le/Edge;` a duplicate of
the third, and the first virtual one of the second direct one's id (a direct and a
virtual method of one signature).

python patch_duplicates.py <edge.dex> <edge3.dex>
"""
import struct
import sys

d = bytearray(open(sys.argv[1], "rb").read())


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


for k in range(u32(0x60)):
    c = u32(0x64) + k * 32
    if string(u32(u32(0x44) + u32(c) * 4)) != "Le/Edge;":
        continue
    o = u32(c + 24)
    sf, o, _ = uleb(o)
    inf, o, _ = uleb(o)
    dm, o, _ = uleb(o)
    vm, o, _ = uleb(o)
    for _ in range(sf + inf):
        _, o, _ = uleb(o)
        _, o, _ = uleb(o)
    idx = 0
    ids = []
    for j in range(dm + vm):
        if j == dm:
            idx = 0
        diff, o, st = uleb(o)
        _, o, _ = uleb(o)
        _, o, _ = uleb(o)
        idx += diff
        ids.append((idx, st))
    st = ids[3][1]
    assert d[st] < 0x80
    d[st] = 0
    st = ids[dm][1]
    assert d[st] < 0x80 and ids[1][0] < 0x80
    d[st] = ids[1][0]

open(sys.argv[2], "wb").write(d)

"""Makes nest.dex of nest0.dex (Nest.smali and NestIn.smali assembled): the method name
`zqz` becomes `z\\nz`, a name with a line break (what no assembler writes), so that the
smali of the class holds a line more than it writes, and the heads after it are told by
where they are. The checksum and signature
are made anew.

Usage: patch_nest.py <nest0.dex> <nest.dex>
"""
import hashlib
import sys
import zlib

data = bytearray(open(sys.argv[1], "rb").read())
at = data.find(b"\x03zqz\x00")
assert at > 0 and data.find(b"\x03zqz\x00", at + 1) < 0
data[at + 2] = 0x0A
data[12:32] = hashlib.sha1(bytes(data[32:])).digest()
data[8:12] = zlib.adler32(bytes(data[12:])).to_bytes(4, "little")
open(sys.argv[2], "wb").write(bytes(data))

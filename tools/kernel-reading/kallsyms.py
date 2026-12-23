# kallsyms.py <kernel.bin> <kallsyms.txt>: the symbol list of a raw 32-bit ARM Linux 4.9 Image, decoded
# from the tables inside it, for a tablet without root or not at hand. Same format as /proc/kallsyms.
# The image has, in order: offsets, relative_base, num_syms, names, markers, token_table, token_index.
import struct, sys

src, dst = sys.argv[1:3]
d = open(src, "rb").read()


def u32(off):
    return struct.unpack_from("<I", d, off)[0]


def token_tables():
    """Find token_index (256 rising u16 from 0) and the 256 printable strings it points into."""
    for idx in range(0, len(d) - 512, 4):
        if d[idx : idx + 2] != b"\0\0":
            continue
        ti = struct.unpack_from("<256H", d, idx)
        if ti[-1] > 4096 or any(b <= a for a, b in zip(ti, ti[1:])):
            continue
        for pad in range(4):  # the table ends with a NUL, then up to 3 bytes of alignment
            tail = idx - pad
            if d[tail - 1] != 0:
                continue
            start = d.rfind(b"\0", 0, tail - 1) + 1 - ti[-1]
            if start > 0 and all(d[start + t - 1] == 0 for t in ti[1:]) and all(32 < d[start + t] < 127 for t in ti):
                return start, [d[start + t : d.index(b"\0", start + t)].decode("latin1") for t in ti]
    sys.exit("token tables not found")


start, tokens = token_tables()

# markers: rising u32 (the names' offset of every 256th symbol), starting at 0, just before the tokens
m = start - 4
while u32(m) == 0 and u32(m - 4) > 0x100:
    m -= 4
markers = [u32(m)]
while markers[-1]:
    m -= 4
    markers.append(u32(m))
markers.reverse()


def walks(pos, n):
    """Do n length-prefixed names from pos agree with every marker?"""
    off = pos
    for i in range(n):
        if i % 256 == 0 and off - pos != markers[i // 256]:
            return False
        off += d[off] + 1
    return True


for p in range(m - 4, 0, -4):
    n = u32(p)  # num_syms: the marker count bounds it, and the names after it must walk
    if (len(markers) - 1) * 256 < n <= len(markers) * 256:
        names = next((p + pad for pad in (4, 8, 16) if walks(p + pad, min(n, 1024)) and walks(p + pad, n)), None)
        if names:
            break
else:
    sys.exit("num_syms not found")

# relative_base: the first kernel address before num_syms (padding may lie between)
rb = next(p - 4 * k for k in range(1, 8) if u32(p - 4 * k) >= 0xC0000000)
base = u32(rb)
offsets = struct.unpack_from("<%dI" % n, d, rb - 4 * n)

syms, pos = [], names
for i in range(n):
    name = "".join(tokens[b] for b in d[pos + 1 : pos + 1 + d[pos]])
    pos += d[pos] + 1
    syms.append(((base + offsets[i]) & 0xFFFFFFFF, name[0], name[1:]))
assert any(name == "_text" and addr == base for addr, _, name in syms), "_text is not at relative_base"
with open(dst, "w", newline="\n") as f:
    f.writelines("%08x %s %s\n" % s for s in syms)
print("%d symbols, base %#x" % (n, base))

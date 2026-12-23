"""Read every exported symbol's CRC out of a raw 4.9 ARM32 kernel Image.

usage: stock_crcs.py <Image or boot.img> <out.symvers>
4.9 layout: __ksymtab* (value, name*) pairs, then __kcrctab* (u32 per symbol, same
order), then __ksymtab_strings. Sections are each sorted by name.
"""
import re
import struct
import sys

BASE = 0xC0008000  # _text: where the raw Image is linked
NAME = re.compile(rb"[A-Za-z_][A-Za-z0-9_.]*\0")

data = open(sys.argv[1], "rb").read()
if data[:8] == b"ANDROID!":  # boot image v0: the kernel starts after one page
    size, page = struct.unpack_from("<I", data, 8)[0], struct.unpack_from("<I", data, 36)[0]
    data = data[page : page + size]
words =struct.unpack("<%dI" % (len(data) // 4), data[: len(data) // 4 * 4])


def name_at(va):
    off = va - BASE
    if not 0 < off < len(data):
        return None
    m = NAME.match(data, off)
    return m.group()[:-1].decode() if m else None  # tail-merged names are fine


# runs of (value, name) pairs; keep the long ones
runs, i = [], 0
while i + 1 < len(words):
    j, names = i, []
    while j + 1 < len(words):
        n = name_at(words[j + 1])
        if n is None or not (words[j] == 0 or words[j] >= 0xC0000000):
            break
        names.append(n)
        j += 2
    if len(names) > 20:
        runs.append((i, names))
        i = j
    else:
        i += 1

# the export tables are the adjacent runs ending where the crc table starts
tab = max(runs, key=lambda r: len(r[1]))
k = runs.index(tab)
block = [tab]
while k + 1 < len(runs) and runs[k + 1][0] == block[-1][0] + 2 * len(block[-1][1]):
    k += 1
    block.append(runs[k])
k = runs.index(tab)
while k and runs[k - 1][0] + 2 * len(runs[k - 1][1]) == block[0][0]:
    k -= 1
    block.insert(0, runs[k])
syms = [n for _, names in block for n in names]
end = block[-1][0] + 2 * len(block[-1][1])
crcs = words[end : end + len(syms)]  # __kcrctab follows the __ksymtab tables
assert len(syms) == len(set(syms)), "duplicate names: wrong runs"
print(f"{len(syms)} symbols in tables of {[len(n) for _, n in block]}")
with open(sys.argv[2], "w", newline="\n") as f:
    for name, crc in zip(syms, crcs):
        f.write(f"0x{crc:08x}\t{name}\tvmlinux\tEXPORT_SYMBOL\n")

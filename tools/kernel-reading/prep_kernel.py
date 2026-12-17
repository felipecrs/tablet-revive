# prep_kernel.py <kernel.bin> <kallsyms.txt> <out_dir>: NOP out ftrace mcount hooks and write a kernel-only symbol list.
import struct, sys, os
src, ks, out = sys.argv[1:4]
base = 0xC0008000
syms = []
for l in open(ks):
    p = l.split()
    if len(p) == 3 and p[1] in "TtWw":                       # kernel text symbols only (module symbols have a 4th [module] field)
        syms.append((int(p[0], 16), p[2], p[1]))
mc = next(a for a, n, t in syms if n == "__gnu_mcount_nc")
etext = int(next(l.split()[0] for l in open(ks) if l.split()[2:3] == ["_etext"]), 16)
data = bytearray(open(src, "rb").read())
NOP = struct.pack("<I", 0xE1A00000); n_bl = n_str = 0
for off in range(4, min(len(data), etext - base) - 3, 4):
    w = struct.unpack_from("<I", data, off)[0]
    if (w >> 24) == 0xEB:                                   # bl, condition always
        imm = w & 0xFFFFFF; imm -= 1 << 24 if imm & 0x800000 else 0
        if base + off + 8 + (imm << 2) == mc:
            data[off:off+4] = NOP; n_bl += 1
            if struct.unpack_from("<I", data, off - 4)[0] == 0xE52DE004: data[off-4:off] = NOP; n_str += 1
os.makedirs(out, exist_ok=True)
open(os.path.join(out, "kernel_nomcount.bin"), "wb").write(data)
with open(os.path.join(out, "ksyms.txt"), "w") as f:
    for a, n, t in sorted(set(syms)):
        if base <= a < etext: f.write("%x %s %s\n" % (a, n, t))
print("mcount=%x etext=%x  bl patched=%d  str lr patched=%d  symbols=%d" % (mc, etext, n_bl, n_str, sum(1 for _ in open(os.path.join(out, "ksyms.txt")))))

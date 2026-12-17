# ko_stubs.py <in.ko> <out.s>: write an ARM stub (bx lr) for every undefined symbol so a linker can lay the module out as an ELF.
import sys
from elftools.elf.elffile import ELFFile
with open(sys.argv[1], "rb") as f:
    e = ELFFile(f)
    st = e.get_section_by_name(".symtab")
    und = sorted({s.name for s in st.iter_symbols() if s["st_shndx"] == "SHN_UNDEF" and s.name})
with open(sys.argv[2], "w") as o:
    o.write(".arch armv7-a\n.arm\n.section .ksyms_stub,\"ax\"\n")
    for n in und:
        o.write(".globl %s\n.type %s,%%function\n%s:\n bx lr\n" % (n, n, n))
print(len(und), "undefined symbols stubbed")

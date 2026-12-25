#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0
"""Turn the NAND library built into the stock kernel into an object a mainline kernel can link.

    delink.py <stock boot.img> <out.S>

The library is Allwinner's libnand (the flash translation layer and the raw NAND access), which has
no source. It is taken from this tablet's own stock kernel, so it is the build that wrote the flash.
Every reference that leaves it becomes a symbol named stock_<name>, which the glue provides
(patches/storage/), and its functions become nc_<name>, both in lower case as the kernel writes
names. The output holds vendor code: it goes in the build tree, never in git.

NAND commands reach the chip only through the controller's command register. The library keeps a
pointer to that register; here it is given a pointer to a plain variable instead, and its three
writes of the register call the glue, which refuses program and erase. check_gate() fails the build
if the library has any other way to the register.
"""

import bisect
import hashlib
import os
import re
import struct
import subprocess
import sys
import tempfile

# The stock kernel inside boot.img: the addresses below are valid for this build only.
KERNEL_SHA256 = "b8cb83d6e71c530344917eb9b867b16b76b167df79f1dcc02456fd36bf36a8be"
BASE = 0xC0008000

# The library sits between the glue built from the public sources and the next driver.
LIB_AFTER = "nand_support_dual_channel"  # last function of the glue
LIB_END = "add_uid_io_stats"  # first function after the library

# Where the library keeps and uses its pointer to the command register (controller base + 0x24):
# address: (stock instruction, veneer, function). Each function saved lr on entry and does not use
# it at these places. A veneer of None drops the instruction: SPI NAND code, never called here, writes
# that register directly.
GATE = {
    0xC057E71C: (0xE5840514, "nc_gate_map_r4", "fill_nctri"),  # str r0, [r4, #0x514]
    0xC057ED90: (0xE5835000, "nc_gate_write_r5", "_normal_cmd_io_send"),  # str r5, [r3]
    0xC057F094: (0xE5837000, "nc_gate_write_r7", "_batch_cmd_io_send"),  # str r7, [r3]
    0xC057F1FC: (0xE5923000, "nc_gate_read_r3", "_batch_cmd_io_wait"),  # ldr r3, [r2]
    0xC057F204: (0xE5823000, "nc_gate_write_r3", "_batch_cmd_io_wait"),  # str r3, [r2]
    0xC0593ED0: (0xE5832024, None, "Spic_init"),  # str r2, [r3, #0x24]
    0xC0592958: (0xE7803104, None, "SpiNandHwSuperResume"),  # str r3, [r0, r4, lsl #2]
}
# calls that return the controller base
BASE_CALLS = {"NAND_GetIOBaseAddr", "RAWNAND_GetIOBaseAddrCH0", "RAWNAND_GetIOBaseAddrCH1"}
# The veneers keep every register and the flags, and do what the instruction they replace did.
VENEERS = """
\t.macro nc_veneer name
\t.type \\name, %function
\\name:
\tpush {r0-r3, r12, lr}
\tmrs r12, apsr
\tpush {r12, lr}
\t.endm
\t.macro nc_return
\tpop {r12, lr}
\tmsr apsr_nzcvq, r12
\tpop {r0-r3, r12, pc}
\t.endm
\tnc_veneer nc_gate_map_r4
\tbl stock_gate_map
\tstr r0, [r4, #0x514]
\tnc_return
\tnc_veneer nc_gate_write_r5
\tmov r0, r5
\tbl stock_gate_write
\tnc_return
\tnc_veneer nc_gate_write_r7
\tmov r0, r7
\tbl stock_gate_write
\tnc_return
\tnc_veneer nc_gate_write_r3
\tmov r0, r3
\tbl stock_gate_write
\tnc_return
\tnc_veneer nc_gate_read_r3
\tbl stock_gate_read
\tstr r0, [sp, #20]\t\t@ the saved r3
\tnc_return"""
# helpers every kernel has under the same name
# The library's chip operations reach the FTL through tables of function pointers, one per flash type.
# Their entries that would change the flash point at the glue instead, which reports success and
# leaves the chip alone: the FTL does a little housekeeping as it starts, and would wait for ever on
# a command the gate had refused. A direct call that got past this still ends at the gate.
CHANGING = {
    "stock_ro_erase": re.compile(r"^m\d+_erase"),
    "stock_ro_write": re.compile(r"^m\d+_write"),
    "stock_ro_mark": re.compile(r"^m\d+_(super_)?bad_block_mark$"),
}
# Functions of the library that would move data elsewhere, which cannot happen without writes: the
# calls to them and the pointers to them go to the glue instead (patches/storage/), and the data
# stays where it is.
REPLACED = {
    "cross_talk_rebuild_current_block": "stock_ro_rebuild",
    "no_cross_talk_rebuild_current_block": "stock_ro_rebuild",
    "power_on_gc": "stock_ro_gc",
    "do_prio_gc": "stock_ro_gc",
    "_nftl_nand_write_logic_page": "stock_ro_rewrite",  # reached through a stored pointer
}
SAME_NAME = {"__aeabi_uidiv", "__aeabi_uidivmod", "memset"}
CMD_POINTER = 0x514  # offset of that pointer in the library's controller struct
BASE_POINTER = 0x4F0  # offset of the controller base there
# every function that touches the pointer; the ones not in GATE only read the register to print it
CMD_POINTER_USERS = {
    "fill_nctri",
    "_normal_cmd_io_send",
    "_batch_cmd_io_send",
    "_batch_cmd_io_wait",
    "save_nctri",
    "ndfc_print_reg",
    "ndfc_print_save_reg",
}

CONDITIONS = "eq ne cs cc mi pl vs vc hi ls ge lt gt le".split() + [""]


def die(message):
    sys.exit("delink.py: " + message)


def kernel_image(boot):
    data = open(boot, "rb").read()
    if data[:8] != b"ANDROID!":
        die(f"{boot} is not an Android boot image")
    size, page = struct.unpack_from("<I", data, 8)[0], struct.unpack_from("<I", data, 36)[0]
    kernel = data[page : page + size]
    digest = hashlib.sha256(kernel).hexdigest()
    if digest != KERNEL_SHA256:
        die(f"not the stock kernel this was written for (sha256 {digest})")
    return kernel


def kallsyms(kernel):
    tool = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../../tools/kernel-reading/kallsyms.py")
    with tempfile.TemporaryDirectory() as tmp:
        image, out = os.path.join(tmp, "kernel.bin"), os.path.join(tmp, "kallsyms.txt")
        with open(image, "wb") as f:
            f.write(kernel)
        subprocess.run([sys.executable, "-I", tool, image, out], check=True, stdout=subprocess.DEVNULL)
        with open(out) as f:
            return sorted((int(a, 16), t, n) for a, t, n in (line.split()[:3] for line in f))


class Delinker:
    def __init__(self, kernel, symbols):
        self.kernel = kernel
        self.symbols = symbols
        self.addrs = [s[0] for s in symbols]
        by_name = {n: a for a, _, n in symbols}
        self.text_start = self.next_symbol(by_name[LIB_AFTER])
        self.text_end = by_name[LIB_END]
        self.image_end = by_name["_end"]
        self.rodata = (by_name["__start_rodata"], by_name["__end_rodata"])
        names = [n for a, t, n in symbols if self.in_lib(a) and t in "tT"]
        self.duplicates = {n for n in names if names.count(n) > 1}
        self.externals = set()
        self.stubbed = set()
        self.replaced = set()
        self.spelled = {}  # lower-case name -> the vendor's, to catch two names that would merge
        self.data_refs = set()  # addresses of the library's variables and tables
        self.strings = set()

    def next_symbol(self, addr):
        return self.addrs[bisect.bisect_right(self.addrs, addr)]

    def symbol_of(self, addr):
        """The symbol at or before addr; among aliases, the first."""
        start = self.addrs[bisect.bisect_right(self.addrs, addr) - 1]
        return self.symbols[bisect.bisect_left(self.addrs, start)]

    def in_lib(self, addr):
        return self.text_start <= addr < self.text_end

    def is_address(self, value):
        return BASE <= value < self.image_end

    def word(self, addr):
        offset = addr - BASE
        return struct.unpack_from("<I", self.kernel, offset)[0] if offset < len(self.kernel) else 0

    def string_at(self, addr):
        """The C string at addr, if addr is in one of the merged string literals. Those have no
        symbols of their own: the whole pool looks like one huge object after the last symbol."""
        if not self.rodata[0] <= addr < self.rodata[1]:
            return None
        start = self.symbol_of(addr)[0]
        if self.next_symbol(start) - start < 0x10000:
            return None
        offset = addr - BASE
        text = self.kernel[offset : self.kernel.index(0, offset)]
        return text if all(31 < c < 127 or c in (9, 10, 13, 27) for c in text) else None

    def lower(self, name):
        if self.spelled.setdefault(name.lower(), name) != name:
            die(f"{name} and {self.spelled[name.lower()]} differ only in case")
        return name.lower()

    def label(self, value, where):
        """What a reference to the address value is called in the output."""
        if self.in_lib(value):
            start, _, name = self.symbol_of(value)
            if start != value:
                return f".Lx_{value:08x}"
            return f"nc_{name.lower()}_{value:08x}" if name in self.duplicates else f"nc_{self.lower(name)}"
        start, kind, name = self.symbol_of(value)
        if kind in "tTwW":
            if start != value:
                die(f"{where:08x} refers to the middle of {name} ({value:08x})")
            self.externals.add(name)
            return name if name in SAME_NAME else "stock_" + self.lower(name)
        if self.string_at(value) is not None:
            self.strings.add(value)
            return f".Ls_{value:08x}"
        self.data_refs.add(value)
        return f".Ld_{value:08x}"

    def replacement(self, value):
        """The glue's function, if the address value is that of a function in REPLACED."""
        if not self.in_lib(value):
            return None
        start, _, name = self.symbol_of(value)
        if start != value or name.lower() not in REPLACED:
            return None
        self.replaced.add(name.lower())
        return REPLACED[name.lower()]

    def functions(self):
        starts = sorted({a for a, t, _ in self.symbols if self.in_lib(a) and t in "tT"})
        return list(zip(starts, starts[1:] + [self.text_end]))

    def literal_pool(self, start, end):
        """Addresses in the function that hold data, not instructions."""
        pool = set()
        for addr in range(start, end, 4):
            if addr in pool:
                continue
            w = self.word(addr)
            if w >> 28 == 0xF:
                continue
            up = w & 0x00800000
            if (w & 0x0F3F0000) == 0x051F0000 or (w & 0x0F7F0000) == 0x055F0000:  # ldr, ldrb [pc]
                offset = w & 0xFFF
            elif (w & 0x0F7F00F0) == 0x014F00D0 or (w & 0x0F7F0090) == 0x015F0090:  # ldrd, ldrh [pc]
                offset = ((w >> 4) & 0xF0) | (w & 0xF)
            elif (w & 0x0FFFFFF0) == 0x079FF100:  # ldrXX pc, [pc, rm, lsl #2]: a table follows
                entry = addr + 8
                while entry < end and start <= self.word(entry) < end:
                    pool.add(entry)
                    entry += 4
                continue
            else:
                continue
            target = addr + 8 + (offset if up else -offset)
            pool.add(target & ~3)
            if (w & 0x0F7F00F0) == 0x014F00D0:
                pool.add(target + 4)
        return pool

    def check_gate(self, start, end, name, pool):
        """Fail if the function reaches the command register some other way than GATE allows. A
        straight walk that follows the registers holding the controller base, and copies and sums
        made from it."""
        offsets = {}  # register -> its offset from the controller base
        for addr in range(start, end, 4):
            if addr in pool:
                continue
            w = self.word(addr)
            if w >> 28 == 0xF:
                continue
            kind, rn, rd, rm = (w >> 25) & 7, (w >> 16) & 15, (w >> 12) & 15, w & 15
            if kind == 3 and w & 0x10:  # media instructions (ubfx, uxtb, ...)
                offsets.pop(rd, None)
            elif kind in (2, 3):  # ldr, str
                load = w & 0x00100000
                offset = w & 0xFFF if kind == 2 else None
                if offset == CMD_POINTER and rn not in (13, 15) and name not in CMD_POINTER_USERS:
                    die(f"{name} at {addr:08x} uses the command register pointer")
                if not load and rn in offsets and addr not in GATE:
                    if offset is None or offsets[rn] + (offset if w & 0x00800000 else -offset) == 0x24:
                        die(f"{name} at {addr:08x} writes through the controller base")
                if load:
                    offsets.pop(rd, None)
                    if offset == BASE_POINTER and rn != 15:
                        offsets[rd] = 0
            elif (w & 0x0FEF0FF0) == 0x01A00000:  # mov rd, rm
                offsets.pop(rd, None)
                if rm in offsets:
                    offsets[rd] = offsets[rm]
            elif (w & 0x0FE00000) == 0x02800000:  # add rd, rn, #imm
                rotate = (w >> 8) & 15
                value = ((w & 0xFF) >> (2 * rotate) | (w & 0xFF) << (32 - 2 * rotate)) & 0xFFFFFFFF
                source = offsets.pop(rn, None) if rn == rd else offsets.get(rn)
                offsets.pop(rd, None)
                if source is not None:
                    offsets[rd] = source + value
                    if offsets[rd] == 0x24 and name != "fill_nctri":
                        die(f"{name} at {addr:08x} makes a pointer to the command register")
            elif kind == 5:  # b, bl: a call gives new values to the scratch registers
                if w & 0x01000000:
                    for r in (0, 1, 2, 3, 12):
                        offsets.pop(r, None)
                    move = w & 0x00FFFFFF
                    target = addr + 8 + ((move - ((move & 0x00800000) << 1)) << 2)
                    if self.symbol_of(target)[2] in BASE_CALLS:
                        offsets[0] = 0
            elif kind in (0, 1):
                offsets.pop(rd, None)

    def text(self):
        out = ["\t.text", "\t.balign 16", "\t.fnstart", "\t.cantunwind"]
        pad = self.text_start & 15
        out.append(f"\t.space {pad}")
        # first pass: which addresses inside functions need a label
        functions = self.functions()
        pools = {start: self.literal_pool(start, end) for start, end in functions}
        lines, interior = [], set()
        for start, end in functions:
            _, _, name = self.symbol_of(start)
            pool = pools[start]
            self.check_gate(start, end, name, pool)
            entry = self.label(start, start)
            lines.append((None, f"\t.global {entry}\n\t.type {entry}, %function\n{entry}:"))
            movw = {}
            for addr in range(start, end, 4):
                w = self.word(addr)
                cond = w >> 28
                suffix = CONDITIONS[cond] if cond < 15 else ""
                if addr in pool:
                    if self.is_address(w):
                        if self.in_lib(w):
                            interior.add(w)
                        lines.append((addr, f"\t.word {self.replacement(w) or self.label(w, addr)}"))
                    else:
                        lines.append((addr, f"\t.word 0x{w:08x}"))
                    continue
                if addr in GATE:
                    stock, veneer, function = GATE[addr]
                    if w != stock or name != function:
                        die(f"{addr:08x} in {name} is {w:08x}, not the {stock:08x} expected in {function}")
                    lines.append((addr, f"\tbl {veneer}" if veneer else "\tmov r0, r0"))
                    continue
                if (w & 0x0E000000) == 0x0A000000 and cond < 15:  # b, bl
                    offset = w & 0x00FFFFFF
                    offset -= (offset & 0x00800000) << 1
                    target = addr + 8 + (offset << 2)
                    op = "bl" if w & 0x01000000 else "b"
                    if self.in_lib(target):
                        glue = self.replacement(target)
                        lines.append((addr, f"\t{op}{suffix} {glue}" if glue else f"\t.inst 0x{w:08x}"))
                        continue
                    if self.symbol_of(target)[2] == "__gnu_mcount_nc":  # the tracer hook and its push
                        if self.word(addr - 4) != 0xE52DE004:
                            die(f"tracer call without its push at {addr:08x}")
                        lines[-1] = (addr - 4, "\tmov r0, r0")
                        lines.append((addr, "\tmov r0, r0"))
                        continue
                    lines.append((addr, f"\t{op}{suffix} {self.label(target, addr)}"))
                    continue
                if (w & 0xFE000000) == 0xFA000000:
                    die(f"blx at {addr:08x}")
                if (w & 0x0FB00000) == 0x03000000 and cond < 15:  # movw, movt
                    rd, imm = (w >> 12) & 15, ((w >> 4) & 0xF000) | (w & 0xFFF)
                    # The halves pair by register and condition (movweq/movwne ... movteq/movtne). One
                    # unconditional movw may also serve a conditional movt, or two of them.
                    if not w & 0x00400000:
                        movw[rd, suffix] = [len(lines), imm, None]
                        lines.append((addr, f"\t.inst 0x{w:08x}"))
                        continue
                    pair = movw.get((rd, suffix)) or movw.get((rd, ""))
                    if pair is None:
                        if 0xC000 <= imm < self.image_end >> 16:
                            die(f"movt without its movw at {addr:08x}")
                    else:
                        index, low, seen = pair
                        value = (imm << 16) | low
                        if seen is not None and seen != value:
                            die(f"one movw, two addresses at {addr:08x}")
                        if self.is_address(value):
                            if self.in_lib(value):
                                interior.add(value)
                            name_of = self.replacement(value) or self.label(value, addr)
                            condition = CONDITIONS[self.word(lines[index][0]) >> 28]
                            lines[index] = (lines[index][0], f"\tmovw{condition} r{rd}, #:lower16:{name_of}")
                            lines.append((addr, f"\tmovt{suffix} r{rd}, #:upper16:{name_of}"))
                            pair[2] = value
                            continue
                lines.append((addr, f"\t.inst 0x{w:08x}"))
        for addr, line in lines:
            if addr in interior and self.symbol_of(addr)[0] != addr:
                out.append(f".Lx_{addr:08x}:")
            out.append(line)
        out.append(VENEERS)
        out.append("\t.fnend")
        return out

    def data(self):
        """The library's variables, tables and strings, laid out as in the stock kernel."""
        # tables hold pointers to more of the library's data, so walk until nothing new turns up
        def extent(addr):
            start = self.symbol_of(addr)[0]
            return start, self.next_symbol(start)

        def kind_of(addr):
            if addr < self.rodata[1]:
                return "rodata"
            return "bss" if addr >= self.symbol_named("__bss_start") else "data"

        pointers = {}  # address of a word in the library's data -> what it points to
        done = set()
        while True:
            todo = [a for a in self.data_refs if extent(a)[0] not in done]
            if not todo:
                break
            for addr in todo:
                start, end = extent(addr)
                if start in done:
                    continue
                done.add(start)
                if kind_of(start) == "bss":
                    continue
                for at in range(start, end - 3, 4):
                    value = self.word(at)
                    if self.is_address(value) and (self.in_lib(value) or self.symbol_of(value)[0] == value
                                                   or self.string_at(value)):
                        pointers[at] = self.replacement(value) or self.label(value, at)
                        if self.in_lib(value):
                            name = self.symbol_of(value)[2]
                            for stub, changes in CHANGING.items():
                                if changes.match(name):
                                    pointers[at] = stub
                                    self.stubbed.add(name)

        out, ranges = [], {}
        for start in done:
            ranges.setdefault(kind_of(start), []).append(start)
        for kind in ("rodata", "data", "bss"):
            starts = sorted(ranges.get(kind, []))
            if not starts:
                continue
            low, high = starts[0], self.next_symbol(starts[-1])
            if high - low > 0x8000:
                die(f"the library's {kind} is spread over {high - low} bytes: {starts[0]:08x} {starts[-1]:08x}")
            out.append(f"\t.section .{kind}")
            out.append("\t.balign 64")
            out.append(f"\t.space {low & 63}")
            marks = {a for a in self.data_refs if low <= a < high}
            symbols = {a for a, _, _ in self.symbols if low <= a < high}
            cuts = sorted(marks | symbols | {low, high} | {a for a in pointers if low <= a < high}
                          | {a + 4 for a in pointers if low <= a < high})
            for begin, end in zip(cuts, cuts[1:]):
                if begin in marks:
                    out.append(f".Ld_{begin:08x}:")
                if kind == "bss":
                    out.append(f"\t.space {end - begin}")
                elif begin in pointers:
                    out.append(f"\t.word {pointers[begin]}")
                else:
                    out.append(bytes_of(self.kernel[begin - BASE : end - BASE]))
            print(f"  {kind}: {low:08x}..{high:08x}, {high - low} bytes, {len(starts)} objects", file=sys.stderr)
        out.append("\t.section .rodata")
        for addr in sorted(self.strings):
            text = self.string_at(addr)
            out.append(f".Ls_{addr:08x}:\n" + bytes_of(text + b"\0"))
        return out

    def symbol_named(self, name):
        return next(a for a, _, n in self.symbols if n == name)


def bytes_of(data):
    return "\n".join("\t.byte " + ", ".join(str(b) for b in data[i : i + 16]) for i in range(0, len(data), 16))


def main():
    boot, out = sys.argv[1:3]
    kernel = kernel_image(boot)
    d = Delinker(kernel, kallsyms(kernel))
    print(f"  text: {d.text_start:08x}..{d.text_end:08x}, {d.text_end - d.text_start} bytes", file=sys.stderr)
    lines = ["/* Vendor code taken from the stock kernel by delink.py. Never commit or share it. */",
             "\t.syntax unified", "\t.arm"]
    lines += d.text()
    lines += d.data()
    if missing := set(REPLACED) - d.replaced:
        die("no reference found to " + " ".join(sorted(missing)))
    lines.append('\t.section .note.GNU-stack, "", %progbits')
    with open(out, "w", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    print("  needs: " + " ".join(sorted(d.externals)), file=sys.stderr)
    print("  left out of the flash tables: " + " ".join(sorted(d.stubbed)), file=sys.stderr)


if __name__ == "__main__":
    main()

# Reading a vendor kernel

For when a device freezes or crashes inside its vendor's closed kernel or kernel module, and the public source is a sibling tree that doesn't match. Worked on the [Multilaser M9S-Go](../devices/multilaser-m9s-go/README.md) on 2026-12-17: a decompiler on the stock kernel found a bug that function tracing and reading a sibling source tree had only narrowed down. The scripts are in [tools/kernel-reading](../tools/kernel-reading).

## Steps

1. **Get the code.** The kernel is in `boot.img` (header `kernel_size`; on the M9S-Go it is a raw, uncompressed ARM image, so offset `page_size` is its first byte). Its symbols: as root, `echo 0 > /proc/sys/kernel/kptr_restrict`, `cat /proc/kallsyms`, then set it back to 2. `_text` is the load address. Modules come from `/vendor/modules`; the stock `mali.ko` kept its symbols and DWARF.
2. **Install the tools with mise.** Ghidra isn't in mise's registry, so use the `github:` backend. Ghidra 12.2 needs JDK 25; with 21 its launcher asks for a JDK and exits.

   ```
   mise install java@temurin-25 "github:NationalSecurityAgency/ghidra@Ghidra_12.2_build"
   ```

3. **Remove the tracer hooks.** A kernel built with `CONFIG_FUNCTION_TRACER` starts every function with `str lr, [sp, #-4]!` and `bl __gnu_mcount_nc`. The hook preserves r0 to r3, but a decompiler treats it as a call and shows its return value as the first argument. [prep_kernel.py](../tools/kernel-reading/prep_kernel.py) turns both instructions into `nop` (32,070 of them in the M9S-Go kernel) and writes a symbol list from `kallsyms`.
4. **Import and decompile headless.** About a minute for a 17 MB kernel with 37,000 symbols. The scripts take a symbol list and function names, and a trailing `*` matches a prefix.

   ```
   analyzeHeadless <project dir> kernel -import kernel_nomcount.bin -loader BinaryLoader \
     -loader-baseAddr 0xc0008000 -processor ARM:LE:32:v7 -noanalysis \
     -scriptPath tools/kernel-reading -preScript ApplyKsyms.java ksyms.txt \
     -postScript DumpDecomp.java out.c 'fence_*' 'sync_file_*'
   ```

   On Windows use `analyzeHeadless.bat` through PowerShell's `Start-Process -ArgumentList`; a quoted command line through `cmd /c` failed.
5. **A `.ko` needs linking first.** It is a relocatable object, which Ghidra and zword don't lay out. [ko_stubs.py](../tools/kernel-reading/ko_stubs.py) writes a one-instruction stub for every undefined symbol; link them with the module as an ARM ELF: `zig cc -target arm-linux-musleabihf -nostdlib -static -Wl,--image-base=0x10000,--no-gc-sections,-z,norelro,-e,0 mali.o stubs.o -o mali_linked.elf` (copy the `.ko` to `.o`; I used the `ziglang` Python package). Ghidra then applies the module's DWARF types and parameter names (importing the `.ko` object directly was not tried).
6. **Check the bytes before you trust the decompile.** Disassemble the function with capstone and read the instructions around the suspect line. The M9S-Go bug was a `ldr r3, [r5]; cmp r5, r3; bne` the decompiler showed as `if (param_2 == *param_2)`; the disassembly confirmed it and gave the exact words to patch.

## zword

[zword](https://github.com/sai2fast/zword) 0.2.3 (Rust, no JVM, Apache-2.0) decompiled the linked module in 3 s, but on ARM32 only 217 of 1,043 functions came out complete (checked 2026-12-17, Windows x64 release, hash checked against its `SHA256SUMS`). Every partial function failed on the same two things: the APCS frame prologue `push {..., fp, ip, lr, pc}` and the return `ldm sp, {..., sp, pc}`, which its lifter reports as "stack register list is unsupported" and "control or predication effect is unsupported"; it also treats `__gnu_mcount_nc` as a normal call. Ghidra 12.2 decompiled the same functions cleanly. Check zword's changelog before choosing: those forms may be supported by now.

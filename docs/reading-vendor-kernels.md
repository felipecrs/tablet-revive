# Reading a vendor kernel

For when a device freezes or crashes inside its vendor's closed kernel or kernel module, and the public source is a sibling tree that doesn't match. Worked on the [Multilaser M9S-Go](../devices/multilaser-m9s-go/README.md) on 2026-12-17: a decompiler on the stock kernel found a bug that function tracing and reading a sibling source tree had only narrowed down. The scripts are in [tools/kernel-reading](../tools/kernel-reading).

## Steps

1. **Get the code.** The kernel is in `boot.img` (header `kernel_size`; on the M9S-Go it is a raw, uncompressed ARM image, so offset `page_size` is its first byte). Its symbols: as root, `echo 0 > /proc/sys/kernel/kptr_restrict`, `cat /proc/kallsyms`, then set it back to 2. `_text` is the load address. Without root, or without the device, [kallsyms.py](../tools/kernel-reading/kallsyms.py) decodes the same list from a raw 32-bit ARM 4.9 kernel image (`python kallsyms.py kernel.bin kallsyms.txt`; the kernel's symbols, not the modules': 87,972 on the M9S-Go, 2026-12-22). Modules come from `/vendor/modules`; the stock `mali.ko` kept its symbols and DWARF.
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
5. **A `.ko` needs no linking.** Ghidra 12.2 imports the relocatable object directly and applies its DWARF types (checked 2026-12-22 on `gslX680new.ko`), and zword reads `.ko` files since 0.2.4. An earlier stub-linking workaround is gone.
6. **Check the bytes before you trust the decompile.** Disassemble the function with capstone and read the instructions around the suspect line. The M9S-Go bug was a `ldr r3, [r5]; cmp r5, r3; bne` the decompiler showed as `if (param_2 == *param_2)`; the disassembly confirmed it and gave the exact words to patch.

## Never rely on one decompiler

`tablet-revive decompile <file> <function>` asks [zword](https://github.com/sai2fast/zword) first and runs Ghidra as well whenever zword's answer has gaps (`__opaque`, lost registers, ARM32 arguments without their types). Both run in Docker with no network and the input read-only; their images are pinned by the releases' checksums. Compare the two, and check the instructions when they disagree: each gets things wrong that the other does not.

On the M9S-Go touch driver (2026-12-22, zword 0.2.4, Ghidra 12.2):

| | zword | Ghidra |
| --- | --- | --- |
| `process_gslX680_data` | 0.4 s; the `__gnu_mcount_nc` hook handled right; 18 `__opaque` gaps, raw registers | 29 s; debug-info types (`gsl_ts *ts`); shows the hook as a call, so the first pointer is wrong |

zword's gaps, reported upstream with a small reproducer: conditional compares and `ands` with a shifted register lose every later register ([sai2fast/zword#126](https://github.com/sai2fast/zword/issues/126)), and ARM32 output ignores DWARF parameter types ([sai2fast/zword#127](https://github.com/sai2fast/zword/issues/127)). Predicated loads and stores are [#107](https://github.com/sai2fast/zword/issues/107).

TODO: drop the ARM32 types rule in `has_gaps` (`tools/tablet-revive/src/container.rs`) once zword#127 is fixed and the pinned release has it.

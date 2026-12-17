# tablet-revive

Cross-platform helpers for reviving old Android tablets (one Rust binary, no shell scripts, no driver install for the read-only commands). Written for the Multilaser M9S-Go; see [manual-steps.md](../../devices/multilaser-m9s-go/manual-steps.md) for the human steps it should grow to cover.

```
cargo run --release -- states                      # USB ids it knows (Allwinner fastboot, early boot, Android)
cargo run --release -- watch --until fastboot      # follow the tablet's USB state; warns on a boot loop
cargo run --release -- boot-patch in.img out.img --kernel-base 0xc0008000 --patch 0xADDR:OLD:NEW
cargo run --release -- screen --out screen.png     # wake the tablet if it is dozing, save a PNG (can show private data)
cargo run --release -- flash-boot boot.img --rollback stock-boot.img --dry-run   # add --yes to flash
```

`watch` exists so nobody waits on `adb` while the tablet is really in fastboot or looping. Exit code 2 on timeout.

`boot-patch` writes a new boot image with instruction words replaced inside its kernel (header v0 with a raw kernel, as on Allwinner tablets) and the `id` hash rewritten. `OLD` and `NEW` are 8 hex digits (a 32-bit word as the disassembler prints it) or 4; `OLD` must match the image or nothing is written. The M9S-Go example is in [its README](../../devices/multilaser-m9s-go/README.md); the method that found the patch is in [Reading a vendor kernel](../../docs/reading-vendor-kernels.md).

`screen` needs adb. `flash-boot` needs adb and fastboot on `PATH`. It checks both images, adb state and battery (at least 50% by default), then reboots to fastboot, waits for the USB id and for `fastboot getvar product` to answer, flashes `boot`, continues, and waits for Android on USB and `sys.boot_completed`. It prints the rollback command at every failure. It refuses to flash without `--yes`, which an agent passes only after the user said yes to that flash in chat. Tested on the M9S-Go on 2026-12-17: the dry run, the refusals and `screen`; the flash path itself ran by hand the same day and is not yet exercised through this command.

Add a row to `KNOWN` in `src/main.rs` for each new SoC's USB ids. Next candidates: the Ghidra preparation in `tools/kernel-reading` (`prep_kernel.py`, `ko_stubs.py`) as Rust commands, and a headless Ghidra runner.

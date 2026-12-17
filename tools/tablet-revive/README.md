# tablet-revive

Cross-platform helpers for reviving old Android tablets (one Rust binary, no shell scripts, no driver install for the read-only commands). Written for the Multilaser M9S-Go; see [manual-steps.md](../../devices/multilaser-m9s-go/manual-steps.md) for the human steps it should grow to cover.

```
cargo run --release -- states                      # USB ids it knows (Allwinner fastboot, early boot, Android)
cargo run --release -- watch --until fastboot      # follow the tablet's USB state; warns on a boot loop
cargo run --release -- boot-patch in.img out.img --kernel-base 0xc0008000 --patch 0xADDR:OLD:NEW
```

`watch` exists so nobody waits on `adb` while the tablet is really in fastboot or looping. Exit code 2 on timeout.

`boot-patch` writes a new boot image with instruction words replaced inside its kernel (header v0 with a raw kernel, as on Allwinner tablets) and the `id` hash rewritten. `OLD` and `NEW` are 8 hex digits (a 32-bit word as the disassembler prints it) or 4; `OLD` must match the image or nothing is written. The M9S-Go example is in [its README](../../devices/multilaser-m9s-go/README.md); the method that found the patch is in [Reading a vendor kernel](../../docs/reading-vendor-kernels.md).

Add a row to `KNOWN` in `src/main.rs` for each new SoC's USB ids. Next candidates: a `fastboot`-state check that tells a hung bootloader from a healthy one, and a checked flash with the rollback image verified first.

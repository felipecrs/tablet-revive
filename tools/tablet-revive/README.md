# tablet-revive

Cross-platform helpers for reviving old Android tablets (one Rust binary, no shell scripts, no driver install for the read-only commands). Written for the Multilaser M9S-Go; see [manual-steps.md](../../devices/multilaser-m9s-go/manual-steps.md) for the human steps it should grow to cover.

```
cargo run --release -- states                      # USB ids it knows (Allwinner fastboot, early boot, Android)
cargo run --release -- watch --until fastboot      # follow the tablet's USB state; warns on a boot loop
cargo run --release -- boot-patch in.img out.img --kernel-base 0xc0008000 --patch 0xADDR:OLD:NEW
cargo run --release -- pack-boot stock-boot.img zImage-dtb out.img --cmdline "console=tty0"   # new kernel, same ramdisk and addresses
cargo run --release -- extract-symbol driver.ko FW_ARRAY out.fw   # a firmware array from a kernel module, as a file
cargo run --release -- fel version                  # boot-ROM USB mode (adb reboot efex); also read, write, exec, reset
cargo run --release -- backup ./backup --wifi        # an app's data, apk and device-owner setup (holds logins)
cargo run --release -- restore ./backup --wifi --dry-run   # add --yes to restore after a reflash
cargo run --release -- load-url /settings    # Fully loads a page over adb, no password; no argument = its start URL
cargo run --release -- screen --out screen.png     # wake the tablet if it is dozing, save a PNG (can show private data)
cargo run --release -- flash-boot boot.img --rollback stock-boot.img --dry-run   # add --yes to flash
cargo run --release -- serial --wait 120 'uname -r'   # test kernel's USB serial shell; --file script.sh
cargo run --release -- touch-test --seconds 45        # says TOUCH NOW, then reports the coordinates
```

`watch` exists so nobody waits on `adb` while the tablet is really in fastboot or looping. Exit code 2 on timeout.

`boot-patch` writes a new boot image with instruction words replaced inside its kernel (header v0 with a raw kernel, as on Allwinner tablets) and the `id` hash rewritten. `OLD` and `NEW` are 8 hex digits (a 32-bit word as the disassembler prints it) or 4; `OLD` must match the image or nothing is written. The M9S-Go example is in [its README](../../devices/multilaser-m9s-go/README.md); the method that found the patch is in [Reading a vendor kernel](../../docs/reading-vendor-kernels.md).

`pack-boot` builds a boot image from a stock one: the kernel is replaced (for a 32-bit ARM kernel, a `zImage` with its device tree appended), the command line optionally, and the ramdisk, load addresses, page size and OS version stay. The `id` hash is recomputed. It writes a new file and refuses a stock image that is not a plain v0 header. Unit-tested; its output for the M9S-Go test kernel was also checked with a separate parser (ramdisk and addresses equal to stock, hash right). Not flashed: see [mainline/](../../devices/multilaser-m9s-go/mainline/README.md).

`extract-symbol` saves the bytes of one data symbol from a 32-bit little-endian ELF file (a stripped-of-nothing kernel module keeps its symbols). The M9S-Go use: the touchscreen firmware `GSL1680_7INCH_FW` in `gslX680new.ko` is the file mainline's `silead` driver loads. Unit-tested on a synthetic ELF; checked on the real module (38,544 bytes, 4,818 pairs, the first is the page select `0xf0`).

`fel` speaks the Allwinner FEL protocol (the one `sunxi-fel` uses) over USB with `nusb`: `version`, `read ADDR LEN FILE`, `write ADDR FILE`, `exec ADDR` and `reset` (clears the bootloader flag in the RTC, then resets through the watchdog so the tablet boots from its flash). On Windows the FEL device needs a WinUSB driver once ([manual-steps.md](../../devices/multilaser-m9s-go/manual-steps.md) row 9). Only the packet layouts and the reset stub are unit-tested; nothing has talked to a real tablet yet.

`serial` runs a command on the test kernel's USB serial shell (the port is found by USB id `1d6b:0104`) and exits with the command's status. `--file` sends a script, which avoids the host shell's quoting rules; output is what lies between two markers the tablet prints, so echo and prompts can't pollute it. `touch-test` waits for Enter (when run in a terminal), shows the countdown and `TOUCH NOW` on the tablet's own screen (`/dev/tty0`), where the person is looking, and in the terminal once the tablet says it is recording, keeps the raw events in `/dev/ev.bin` there and a dump on this computer, and reports fingers, positions, ranges and the touch interrupt count. It was added because a hand-typed version lost a person's touches twice. Both are unit-tested on their parsing; both were run on the M9S-Go on 2026-12-22, `touch-test` with real fingers.

`screen` needs adb. `flash-boot` needs adb and fastboot on `PATH`. It checks both images, adb state and battery (at least 50% by default), then reboots to fastboot, waits for the USB id and for `fastboot getvar product` to answer, flashes `boot`, continues, and waits for Android on USB and `sys.boot_completed`. It prints the rollback command at every failure. It refuses to flash without `--yes`, which an agent passes only after the user said yes to that flash in chat. Tested on the M9S-Go on 2026-12-17: the dry run, the refusals and `screen`; the flash path itself ran by hand the same day and is not yet exercised through this command.

`backup` and `restore` need root (`su 0`, as on a userdebug image). `backup` stops the app for a few seconds, has `tar` write a file on the tablet and pulls it, then checks that the archive is complete and lists its contents; the default package is Fully Kiosk. `restore` installs the apk if it is missing, makes the app device owner again (`dpm set-device-owner`, which needs one user and no accounts), unpacks the data, hands it to the app's new uid, relabels it for SELinux and starts the app. `--wifi` also saves and restores the Wi-Fi settings, which hold the password. Tested on the M9S-Go on 2026-12-17: `backup` end to end (1,446 files, none missing against the tablet), the unpack, ownership and relabel steps on a scratch folder, and the dry run and refusals of `restore`. Not tested: a restore after a real reflash.

`load-url` sends Fully Kiosk Browser an Android VIEW intent over adb, so it needs no Remote Admin password. A path (`/settings`) is added to the host of Fully's start URL, which it reads as root and never prints; a full URL needs no root; no argument loads the start URL again, which is how you go back to the kiosk dashboard. Tested on the M9S-Go on 2026-12-17 (Fully 1.61.4-emm, Android 10, kiosk mode off): a page on the host loaded, and bad input is refused. Not tested: the no-argument form on the device, and whether the intent gets past Fully's kiosk lock when kiosk mode is on.

Add a row to `KNOWN` in `src/main.rs` for each new SoC's USB ids. Next candidates: the Ghidra preparation in `tools/kernel-reading` (`prep_kernel.py`, `ko_stubs.py`) as Rust commands, and a headless Ghidra runner.

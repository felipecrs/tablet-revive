# tablet-revive

Cross-platform helpers for reviving old Android tablets: one Rust binary, no shell scripts, no driver to install for the read-only commands. It should grow to cover each device's `manual-steps.md`.

```
tablet-revive states                      # the USB ids the tablet shows in each state
tablet-revive watch --until fastboot      # follow the tablet's USB state; warns on a boot loop
tablet-revive boot-patch in.img out.img --kernel-base 0xc0008000 --patch 0xADDR:OLD:NEW
tablet-revive pack-boot stock-boot.img zImage-dtb out.img --cmdline "console=tty0"   # new kernel, same ramdisk and addresses
tablet-revive extract-symbol driver.ko FW_ARRAY out.fw   # a firmware array from a kernel module, as a file
tablet-revive fel version                 # boot-ROM USB mode (adb reboot efex); also read, write, exec, reset
tablet-revive backup $HOME/tablet-backup --wifi       # an app's data, apk and device-owner setup (holds logins)
tablet-revive restore $HOME/tablet-backup --wifi --dry-run   # add --yes to restore after a reflash
tablet-revive load-url /settings          # Fully loads a page over adb, no password; no argument = its start URL
tablet-revive screen --out screen.png     # wake the tablet if it is dozing, save a PNG (can show private data)
tablet-revive flash-boot boot.img --rollback stock-boot.img --dry-run   # add --yes to flash
tablet-revive shell --wait 120 'uname -r' # test kernel's shell: USB network, else serial
tablet-revive push x.ko /dev/x.ko         # copy over the USB network, SHA-1 checked
tablet-revive kexec zImage board.dtb      # start another kernel on the running one
tablet-revive boot                        # build and run from RAM with fastboot boot; --card or --nand starts a whole system, --ram runs Cheip OS from RAM
tablet-revive dev                         # rebuild in Docker and kexec
tablet-revive scrub --check works.sh      # which register left by the bootloader or Android does a feature need
tablet-revive android                     # back to Android, and wait until it has booted
tablet-revive ask 'Press power' --until key   # show it on the tablet's screen, wait for it
tablet-revive wifi-join                   # asks for your Wi-Fi's name and password, joins from the test kernel or the card's system
tablet-revive card --yes                  # build the SD card system and write it (erases the card); --cheip for Cheip OS
tablet-revive check                       # checkpatch and device tree schemas
tablet-revive decompile driver.ko function   # zword, then Ghidra where zword has gaps
tablet-revive download URL --sha256 HEX   # resume and verify; SourceForge links work
tablet-revive touch-test --seconds 45     # says TOUCH NOW, then reports the coordinates
tablet-revive pattern --cycle             # colour bars and an edge frame to check by eye; bright, dim, off
tablet-revive lock name --wait            # share one tablet between sessions; unlock name
tablet-revive lock name --wait -- cmd     # hold it while cmd runs, then unlock
```

What was checked on real hardware is in each device's README.

## The device file

`states`, `watch`, `flash-boot`, `boot`, `dev`, `scrub`, `android`, `kexec`, `card`, `check`, `wifi-join`, `touch-test` and `fel reset` need to know the tablet. They read `devices/<vendor>-<model>/device.toml` ([template](../../devices/_template/device.toml)), found in this order:

1. `--device <folder>` or `TABLET_DEVICE`.
2. The folder you work on or run in, and its parents.
3. The only device under `devices/`.

## What `boot`, `dev`, `check` and `card` expect

They run scripts in the device's `mainline/` folder (the M9S-Go's is the example):

| Script | Must produce |
| --- | --- |
| `docker.sh <command>` | runs a command in the build container |
| `build.sh` | `$HOME/<work>/out/zImage` and the device tree |
| `stub/build.sh` | `out/kernel-stub.bin`, which `boot` runs |
| `rootfs/build.sh` | `out/card/disk.img`, for `card` |
| `cheip/build.sh` | `out/cheip/disk.img`, for `card --cheip` |
| `check.sh` | exit status of the kernel's own checks |
| `scrub/registers.txt` | the registers `scrub` resets (`name address reset [mask] [keep]`); the start stub must take its table |

The test kernel must offer a serial gadget `1d6b:0104` and a root shell on `172.16.42.1:2323`.

## Notes

`watch` exists so nobody waits on `adb` while the tablet is really in fastboot or looping. Exit code 2 on timeout.

`boot-patch` writes a new boot image with instruction words replaced inside its kernel (header v0 with a raw kernel, as on Allwinner tablets) and the `id` hash rewritten. `OLD` and `NEW` are 8 hex digits (a 32-bit word as the disassembler prints it) or 4; `OLD` must match the image or nothing is written.

`pack-boot` builds a boot image from a stock one: the kernel is replaced (for a 32-bit ARM kernel, a `zImage` with its device tree appended), the command line optionally, and the ramdisk, load addresses, page size and OS version stay. It writes a new file and refuses a stock image that is not a plain v0 header.

`extract-symbol` saves the bytes of one data symbol from a 32-bit little-endian ELF file (a kernel module keeps its symbols).

`fel` speaks the Allwinner FEL protocol (the one `sunxi-fel` uses) over USB with `nusb`. `reset` clears the bootloader flag and resets through the watchdog, so the tablet boots from its flash. On Windows the FEL device needs a WinUSB driver once.

`lock <name>` holds the tablet for 30 minutes (lock again to renew) and `unlock <name>` frees it. `--wait` stands in line, `--first` goes to its head, and `lock` alone shows the holder and the line. Install one copy for everyone (`cargo install --path tools/tablet-revive`): older builds don't see the line. While another `TABLET_OWNER` holds it, every command that touches the tablet refuses, except `watch`. `lock <name> -- <command>` holds it for as long as the command runs, renewing as it goes, sets `TABLET_OWNER` for it, unlocks when it ends, also when it fails or gets Ctrl-C, and exits with its status. Ctrl-C while it still waits in line just gives up. It unlocks a hold you took by hand before, too; inside another `lock <name> --`, the unlocking is left to the outer one. Killing `tablet-revive` itself leaves the lock to expire.

Commands that use `adb` take `--serial`, else `ANDROID_SERIAL`, else the only device on USB: network devices (`ip:port`, mDNS) and emulators are never picked. In Git Bash, a tablet path that the shell rewrote into a Windows one (`push`, `load-url`, a `shell` command that is one path) is turned back. `/bin/x` and `/usr/bin/x` look the same after that, so a `shell` command keeps only `x`, which the tablet finds on its `PATH`, and `push` refuses them (set `MSYS_NO_PATHCONV=1`).

`android` reboots the test kernel, or continues from fastboot, and waits for `sys.boot_completed`.

`ask` is for a step that needs hands: it writes the instruction on the tablet's screen with the test kernel's console, and ends at the first touch (`--until touch`, the default) or hardware button (`--until key`), or exits with status 2 after `--timeout` seconds. It is for the test environment: a graphical system on the card, such as Cheip OS, is likely to cover the message (not looked at).

`flash-boot` needs `adb` and `fastboot` on `PATH`. It checks both images and, from Android, the battery (at least 50% by default; from fastboot or the mainline kernel there is none to read, so it needs `--min-battery 0`). It then gets the tablet into fastboot, waits for the USB id and for `fastboot getvar product` to answer, flashes, continues, and waits for Android and `sys.boot_completed`. It prints the rollback command at every failure and refuses to flash without `--yes`.

`flash-boot --mainline` is for an image with a kernel built by `boot --nand --fallback`, flashed to `boot`, and refuses any other: it waits until the mainline system has cleared the bootloader's fastboot flag, and puts the rollback image back if the tablet ends in fastboot instead. Run once on a tablet, where the image came up (2026-12-25), so putting the rollback image back has not run.

`backup` and `restore` need root (`su 0`, as on a userdebug image). `backup` stops the app for a few seconds, archives its data on the tablet, pulls it and checks it is complete; the default package is Fully Kiosk Browser. `restore` installs the apk if it is missing, makes the app device owner again (`dpm set-device-owner`, which needs one user and no accounts), replaces the app's data with the backup's and relabels it for SELinux. `--wifi` also saves and restores the Wi-Fi settings, which hold the password.

`load-url` sends Fully Kiosk Browser an Android VIEW intent over adb, so it needs no Remote Admin password. A path (`/settings`) is added to the host of Fully's start URL, which it reads as root and never prints; a full URL needs no root; no argument loads the start URL again.

`shell` runs a command on the test kernel and exits with its status: over TCP when the tablet's network adapter is up, else over its serial port. A serial port counts only once something on the tablet answers on it, so `--wait` also waits out a system that is still starting (or one with no reader there, such as Cheip, until its network is up). `--file` sends a script, which avoids the host shell's quoting rules. `push` copies over the network only and compares SHA-1 on both sides. `kexec` pushes a zImage and device tree, arms the start stub's watcher to reset the tablet if the new kernel stays silent, jumps and waits.

`wifi-join` asks for a network's name and password here (hidden as typed), sends the tablet only the derived WPA2 key and runs `wifi/join.sh` from the device's mainline folder, after its driver is loaded. `--save FILE` only asks and writes that file, with no tablet, and `--conf FILE` joins with it later: for typing now and testing when the tablet is free. Run on the M9S-Go on 2026-12-23 with `--conf`.

`card` builds the SD card's Alpine image (`rootfs/`), or with `--cheip` the postmarketOS one with the Cheip OS shell (`cheip/`), writes it over the network and reads it back from the card to compare. It refuses a mounted card and anything the kernel does not call an SD card (an eMMC, a partition), and needs `--yes`.

`touch-test` shows `TOUCH NOW` on the tablet's own screen, keeps the raw events on the tablet, then reports fingers, positions and the interrupt count.

`boot` wraps the kernel as a `uImage`, gets the tablet into fastboot from wherever it is and runs it from RAM; nothing is flashed. `boot` and `dev` stay in RAM unless `--card` is given, which hands over to the system on the SD card. `boot --ram` needs no card: it builds the postmarketOS image as `card --cheip` does (privileged Docker and the vendor's firmware), copies it into compressed RAM and switches to it. `boot --nand` hands over to the root on internal storage, `--fallback` builds the variant for the `boot` partition, and `--kernel` runs a prebuilt kernel as it is. `boot`, `dev`, `scrub`, `check` and `decompile` need Docker (inside WSL on Windows). `boot`, `scrub`, `flash-boot`, `backup` and `restore` need `adb` and `fastboot`. `decompile` uses [two decompilers on purpose](../../docs/reading-vendor-kernels.md#never-rely-on-one-decompiler). `download` handles SourceForge's download hosts, resumes a `.part` file and refuses HTML in place of a file.

`scrub` finds what a driver takes over from the bootloader or Android without saying so. It boots the test kernel from RAM with the registers of `scrub/registers.txt` at their reset values, written by the start stub before Linux starts, runs `--check` (a script for the test kernel, exit 0 means the feature works), and halves the set until only what the check needs is left. A check can fail by chance, so a failure counts only when a second boot fails too. The first boot changes nothing and lists what Linux inherits; without `--check` it stops there. `--push FILE=/path` copies files before the check, `--dtb` boots another device tree, `--skip NAME` leaves a register alone. It ends in Android, with the registers that survive a reset (`keep`) as it found them. See the [M9S-Go's notes](../../devices/multilaser-m9s-go/mainline/README.md#inherited-state).

A command that takes a second or more ends with `[took …]`, and `boot`, `dev` and `kexec` report each step, all on stderr.

Next candidate: the raw-kernel preparation in `tools/kernel-reading` (`prep_kernel.py`) as part of `decompile`.

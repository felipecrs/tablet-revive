# Mainline Linux on the Multilaser M9S-Go (Allwinner A50)

Goal: run [Cheip OS](https://github.com/cheipstudio-cmyk/cheip-os) (postmarketOS with a Rust shell) on this tablet. Cheip's [porting guide](https://github.com/cheipstudio-cmyk/cheip-os/blob/main/docs/PORTING.md) needs a mainline kernel with DRM/KMS; the stock 4.9.56 kernel has `# CONFIG_DRM is not set`. Mainline has no A50, so this folder adds it.

Later goal: upstream the A50 support (clocks, pin controller, MMC, I2C retry, device trees) through [linux-sunxi](https://linux-sunxi.org/) and record the findings on their wiki, so the next owner of an A50 board doesn't start from zero. Every change here is written to be sent: `tablet-revive check` clean, bindings documented and in their own patches, signed off. Mailing list posts and wiki edits are drafts for the owner to send.

Status on 2026-12-22: **mainline 7.4 boots on the tablet** and an interactive shell runs on it over USB (see [First mainline boot](#first-mainline-boot-2026-12-22)). Everything below about the earlier silent failures is kept as history.

## What is here

Review of the patches, for anything meant to go upstream: `tablet-revive check` runs `checkpatch.pl` and the device tree schema check. On 2026-12-22 it found no errors and 40 warnings (commit wrapping, `MAINTAINERS`, licence headers, compatibles without a binding document, and the PMIC binding wanting an interrupt, wired since). On 2026-12-23, with every patch here together: no errors, 42 warnings and 3 checks, and the schema check reports only the compatibles without a binding document. It exits 1 while any warning is left.

| Part | Where | State |
| --- | --- | --- |
| Clock driver `ccu-sun8i-a50` (PLLs, buses, MMC, UART, I2C, SPI, USB, DE/TCON, GPU, VE, audio gates and resets) | `patches/0001`, `0002` | compiles (kernel 7.4.0, gcc 15.2); 70 of the vendor's 109 registers sit at the same offset as the A100's CCU |
| Pin controllers (`PB`..`PH` and the `PL` bank), 93 + 13 pins | `patches/0003` | compiles; tables converted mechanically from the vendor `pinctrl-sun8iw15p1` |
| Device tree: SoC `sun8i-a50.dtsi` and the tablet `sun8i-a50-multilaser-m9s-go.dts` | `patches/0004`, `0006` | compiles without warnings |
| Config fragment `a50.config` on top of `sunxi_defconfig` | `patches/0005` | builds a 9 MB `zImage` (2026-12-23) |
| Test `init`: shows the kernel, CPUs, memory and shell address on the screen, logs what the kernel found to the ramoops pmsg zone, brings up a USB serial gadget with a shell on it, reboots after `BOOT_SECONDS` (default 40) | `initramfs/init.c`, `initramfs/busybox.sh` (static ARM busybox 1.37.0, checksum-checked) | boots under QEMU (an emulated Orange Pi PC, so only the image and `init` are proven) |
| `build.sh`: fetches mainline at the base commit, applies the patches (and `patches/test/`, the crash-dump reset for the test loop, not for mainline), builds `zImage-dtb` | `build.sh` | works |
| Start stub: logs a breadcrumb, arms the watchdog and sets the test loop's deadline (`WATCH_SECONDS`) | `stub/start.S`, `stub/build.sh` | works |
| XR829 Wi-Fi: the kernel's part, and the vendor driver built out of tree and packed with its firmware for a test on the tablet (see [Wi-Fi](#wi-fi-2026-12-23)) | `patches/wifi/`, `wifi/` | scans and joins WPA2 on the tablet (2026-12-23) |
| Temperature sensor and CPU frequency scaling (see [Temperature and CPU speed](#temperature-and-cpu-speed-2026-12-23)) | `patches/thermal/` | works on the tablet from a cold `boot` (2026-12-23) |
| A CPU idle state and a suspend-to-RAM driver, both off (see [CPU idle and suspend to RAM](#cpu-idle-and-suspend-to-ram-2026-12-24)) | `patches/suspend/` | idle state off, the tablet died with it on; suspend has not woken it (2026-12-24) |
| Battery protection: a charge limit in the battery driver (see [Battery protection](#battery-protection-2026-12-24)) | `patches/charge-limit/` | stops at the limit on the tablet (2026-12-24) |
| Mali-400 GPU with mainline's `lima` (see [GPU](#gpu-2026-12-23)) | `patches/gpu/` | renders on the tablet, and Cheip's shell uses it (2026-12-23) |
| Video engine with mainline's `cedrus` (see [Video engine](#video-engine-2026-12-24)) and its test userland | `patches/video/`, `video/` | decodes H.264, HEVC, MPEG-2 and VP8 on the tablet (2026-12-24) |
| Camera: A50 capture driver, GC030A sensor driver, MIPI CSI-2 receiver, and libcamera's support for them (see [Camera](#camera-2026-12-25)) | `patches/camera/`, `camera/`, `cheip/libcamera/` | pictures through libcamera on the tablet; the only ones looked at are the sensor's test pattern (2026-12-25) |
| Internal storage (NAND), read-only, and Cheip started from it (see [Internal storage](#internal-storage)) | `patches/storage/`, `storage/`, `cheip/squashfs.sh` | reads match Android's (from RAM, 2026-12-24); Cheip starts from `/cache` with the image in `recovery` and in `boot` (2026-12-25) |
| `tablet-revive pack-boot`: wraps `zImage-dtb` into a boot image made from the stock one | `../../../tools/tablet-revive` | unit-tested |

The patches apply to mainline `c912c0c963de8cfd561de2f7711a06eb3a623f6c` (2026-12-21, reports 7.4.0). Build: `bash docker.sh bash build.sh` in Linux or WSL; the compilers are in the container.

`build.sh` applies `patches/*.patch`, then each `patches/<topic>/` folder in alphabetical order, then `patches/test/`. A driver gets its own `patches/<topic>/` and a section below.

The GSL1680 touch firmware is the vendor's and is not in this repository. `build.sh` looks for it at `$HOME/tablet-private/multilaser-m9s-go/gsl1680-multilaser-m9s-go.fw` (inside WSL on Windows), or where `TOUCH_FIRMWARE` says when you start the build inside WSL or Linux (on Windows, `tablet-revive` does not forward it); without it the image has no touchscreen.

## How the first boot works

- The stock bootloader jumps to the kernel at `0x40008000`. `fastboot boot` runs a kernel from RAM when it is a `uImage` (see [the test loop](#the-test-loop)); the `boot` partition is left as it is.
- The image is the stock boot image with the kernel swapped: a `zImage` with this tablet's device tree appended (`CONFIG_ARM_APPENDED_DTB`), so the bootloader's own device tree is ignored. The stock ramdisk stays in the image and goes unused.
- The kernel talks PSCI to the secure monitor the bootloader leaves at `0x48000000` (the vendor tree has the same `/memreserve/` ranges and the same `psci-0.2` node).
- The screen is the 1024x600 framebuffer the bootloader already set up at `0x46400000` (`simple-framebuffer` in the device tree, shown by `simpledrm` and `fbcon`). The display engine stays untouched, so the kernel must not switch off clocks it doesn't know: the command line has `clk_ignore_unused pd_ignore_unused`.
- The device tree reserves the vendor's ramoops region (`0x48106000`, 384 KiB, same sizes as the stock kernel). The test kernel runs on all [four cores](#four-cores-and-hang-recovery-2026-12-23) and leaves through the firmware's crash-dump request, which keeps the RAM, so Android reads the log from `/sys/fs/pstore` afterwards (see [the log channel](#the-log-channel-that-works-ramoops-crash-dump-pstore-2026-12-22)).
- `init` mounts proc, sys, devtmpfs, debugfs and pstore, then shows one still screen: kernel version, CPU count, memory, the shell's address and when it reboots. After 30 s it writes to `/dev/pmsg0` (the ramoops pmsg zone) only: kernel and warnings, devices (MMC hosts, network, input, block, DRM, USB device controller), the clock tree as the mainline driver reads it, interrupts. It then reboots after `BOOT_SECONDS`, and the deadline resets the tablet anyway, so a test image can't leave it stuck.
- The clock tree in that log is the most useful check of the new clock driver: the bootloader's register values go through it, and the rates can be compared with `devices/.../hardware-dump` `clk-summary.txt` from the running stock kernel.

## The test loop

Needs `tablet-revive` (`cargo install --path tools/tablet-revive`), `adb` and `fastboot`, root on the Android side (`su`), and Docker (in WSL on Windows). The compilers, `ccache` and the schema checker live in the build container (`docker/`, run by `docker.sh`), so nothing else is installed. Run from the device folder, `devices/multilaser-m9s-go/`; no one has to touch the tablet.

```
tablet-revive boot        # from Android, the test kernel or fastboot
tablet-revive dev         # rebuild and kexec: the loop
tablet-revive check       # checkpatch and the device tree schema check
tablet-revive shell 'dmesg | tail'                           # also: push <file> <path>, kexec <zImage> <dtb>
```

- `boot` builds the kernel and the start stub, wraps them as a `uImage`, gets the tablet into fastboot and runs it from RAM: nothing is flashed, and it takes 42 s from a running test kernel (2026-12-22). From the test kernel it writes `0x5f` to the RTC word u-boot reads at start (`0x07000118`) and lets the deadline reset the tablet, which works even when a reboot would hang; from Android it is `adb reboot bootloader`. The session ends by itself after 45 minutes, or with `shell 'reboot -f'`: the tablet resets into what `boot` holds (from Android, the log is in pstore).
- The test kernel is on the USB cable twice: a serial port (`1d6b:0104`) and a network adapter (CDC NCM; Windows 11 binds its own `UsbNcm` driver). The tablet is `172.16.42.1`, gives the PC `172.16.42.2` by DHCP with no route or DNS, and runs a root shell on TCP 2323. It is as open as the serial port; only the cable reaches it.
- `dev` rebuilds in the container and starts the new kernel with `kexec`: 13.5 s with nothing changed (3 s build, 10 s jump), against 3 to 4 minutes through flash and Android. Before jumping it sets the deadline to 90 s, so the tablet resets unless the new kernel answers. The new kernel gets the running one's command line, so a change to the device tree's `bootargs` needs `boot`.
- `tablet-revive shell --wait` waits until the shell answers: the serial port can show up before anything reads it. On 2026-12-25, on a system still starting, the tool from before failed 5 s into the wait ("semaphore timeout period has expired"), and this one got the shell 14 s in.
- A driver built as a module needs neither: `push x.ko /dev/x.ko`, then `shell 'insmod /dev/x.ko'` (8 MB copies in 2 s).
- A kernel that reset leaves its log in pstore: read it from Android with `adb shell su 0 cat /sys/fs/pstore/console-ramoops-0`.
- `stub/build.sh` prepends a 1 KiB stub; `WATCH_SECONDS` sets the deadline: the kernel resets the tablet that long after it starts (default 45).
- Nothing needs a rollback: a reset lands in what `boot` holds, which the test loop does not write. Reading the log through Android, and `tablet-revive android`, need Android there, and this tablet's `boot` holds mainline since 2026-12-25 ([Internal storage](#internal-storage)). The `recovery` slot holds the stock recovery image again (flashed and checked by SHA-256 on 2026-12-23; Android booted afterwards). Android sometimes reboots itself into `recovery` (a crash loop in `llkd`); booting into the stock recovery menu has not been tried.

Build times in the container, on 16 threads (2026-12-22): nothing changed 2.3 s; one driver changed 9.7 s; full build with an empty `ccache` 209 s, rebuilt from a warm one 15 s. Two things made every build slow before that: `build.sh` reconfigured the kernel and rewrote the initramfs inputs on each run, and a new container hostname made the kernel relink each time (`KBUILD_BUILD_HOST`). `mr-boxington`, a Rust build cache, cannot cache the kernel: it skips every compile with a `-Wp,` flag ([limits](https://mr-boxington.jdx.dev/limits)), and the kernel passes one on every file.

## Inherited state

The bootloader and Android leave clocks running, resets released and pins set up, and a driver that forgets to do it itself works by luck. `tablet-revive scrub` finds such a case: the start stub puts the registers of [`scrub/registers.txt`](scrub/registers.txt) back to their datasheet reset values before Linux starts, and the tool halves that set until only what a check needs is left. No voltage is touched, the RAM, CPU and bus clocks, the secure monitor's and arisc's blocks, the raw NAND's pins and clocks and the test kernel's USB are left alone, and the watchdog is armed before the first write.

```
# what Linux inherits: one boot, nothing written
tablet-revive scrub devices/multilaser-m9s-go/mainline

# the known case: Wi-Fi without the device tree's claim on the 32 kHz clock
bash devices/multilaser-m9s-go/mainline/docker.sh bash scrub/no-32k.sh    # in Linux or WSL
bash devices/multilaser-m9s-go/mainline/wifi/build.sh
tablet-revive scrub devices/multilaser-m9s-go/mainline --dtb no-32k.dtb --push wifi/wifi.tar=/wifi.tar --check wifi/scan.sh
```

Run on the tablet on 2026-12-24, from RAM, with a Wi-Fi scan (`wifi/scan.sh`) as the check:

| Run | Result | Boots and time |
| --- | --- | --- |
| Without the 32 kHz claim (`no-32k.dtb`) | 29 of the 77 registers the list had then were not at reset. Named `LOSC_OUT_GATING` (`0x07000060`: held 1, reset 0) by itself; the other 28 at reset worked | 16, 10 min 17 s |
| Normal device tree | All 29 at reset worked: nothing inherited matters to the scan | 2, 2 min 15 s |

Port C and the NAND clocks then came off the list, leaving 67. With that list an audit (24 not at reset) and a plain boot of the test kernel worked (2026-12-24). The two searches above were not run again, and `--skip` has not been run on the tablet.

## The system on the SD card

Since 2026-12-22 the tablet runs Alpine Linux 3.25 (the base postmarketOS is built on) from its microSD slot, on the mainline kernel, and `ssh root@172.16.42.1` logs in over the USB cable (Cheip's porting goal).

```
tablet-revive card --yes          # build the image and write it (erases the card)
tablet-revive dev --card          # rebuild, kexec and start the card's system
```

- `rootfs/Dockerfile` builds a 257 MB disk image with one ext4 partition without running any ARM code: `apk` unpacks the packages, and the program links come from an x86 busybox of the same version. `card` writes it over the USB network, gzipped, and reads it back to compare (33 s to 2.5 min on an old 8 GB Samsung).
- With `--card`, the test initramfs switches to the card when its root has `/etc/a50-root`. The USB serial and network gadgets carry on: a login on the screen, a root shell on the serial port and TCP 2323, DHCP for the PC, and `dropbear` without a password (only the cable reaches it).
- At its first boot the root grows to the whole card, (127 s on that card). It runs in the background so that logins don't wait for it, which no freshly written card has tried yet. `local.d` moves the deadline a day ahead.
- `dev` works from the card system too (23.5 s).
- After a `kexec` the card's first probe fails with `-110` and a second one works, so the init program re-probes once. Power-off time is not the cause (500 ms off did not help, an immediate re-probe did).
- Unexplained: after the first write, the first boot found a bad journal checksum and 16 MB differing from the image, although the read-back right after writing had matched. Writing again fixed it; neither a 30 s wait nor an immediate restart reproduced it.

## Cheip OS on the card (2026-12-23)

`card --cheip` writes postmarketOS with the Cheip OS shell instead of Alpine. The shell comes up on the screen, rendering with the [GPU](#gpu-2026-12-23), and `ssh user@172.16.42.1` logs in. Touch, sound, Wi-Fi, the battery, the power key, the clock and postmarketOS's firewall are set up at every boot, and a service starts [Bluetooth](#bluetooth) (not yet checked on the tablet). The device folder, the image build and what was checked are in [`cheip/`](cheip/README.md). `card` without `--cheip` still writes Alpine. Without a working card, `boot --ram` runs the same system from RAM.

```
tablet-revive boot devices/multilaser-m9s-go/mainline
tablet-revive card devices/multilaser-m9s-go/mainline --cheip --yes   # erases the card
tablet-revive boot devices/multilaser-m9s-go/mainline --card
```

## Internal storage

On 2026-12-24, on the tablet, from RAM with `fastboot boot`: the driver reads what Android reads, Cheip starts from `/cache`, and an image that fails ends in fastboot by itself. On 2026-12-25 the image also started [from the partitions](#started-from-the-partitions-2026-12-25).

The reads were compared by SHA-256: `system` (2 GB, in 64 MB chunks), `boot`, `vendor`, `recovery`, `env`, `bootloader`, `dto`, `misc`, `empty` and `/cache/root.squashfs` are identical. `UDISK`, `mbr`, `metadata`, `private`, `frp` and `media_data` were not compared. All of these had been in place for a while: a `boot` flashed shortly before did [not read back whole](#started-from-the-partitions-2026-12-25). Android writes to `system`'s superblock at every start, so both sides have to be read with no Android start in between. While starting on that run, the translation layer asked for 700 erases and programs, to move the block it was still writing ([why that matters](#started-from-the-partitions-2026-12-25)); the stubs answered them (with `patches/storage/0005` there are none), and the gate had nothing to refuse. One read (block 4, page 0) logged an ECC error. Not handled: the library asks for 1.8 V pins, which the glue ignores.

The NAND is a raw chip behind Allwinner's flash translation layer (FTL), which exists only as a closed library inside the stock kernel. Mainline reads it with that library: at build time `storage/delink.py` turns the copy in this tablet's own stock boot image back into a linkable object, and `patches/storage/` holds the GPL code around it, modelled on Allwinner's OS layer. Put the stock image at `$HOME/tablet-private/multilaser-m9s-go/boot.img` (or set `STOCK_BOOT`); without it the kernel builds without the driver. The extracted code is the vendor's and stays in the build tree.

The disk cannot write the flash. Every command reaches the chip through one register, the library's pointer to it is replaced with a gate, and `delink.py` fails the build on any other write through the controller's base address that it can follow. The gate passes what reads, identifies, resets or sets features, refuses other first and second commands, and refuses data going towards the chip except the parameters of "set features". The library's function tables also point erase, program and bad-block mark at stubs that report success and log the address.

A faked success is not enough where the library then relies on the result, as its decompiled code shows (2026-12-25). At start and after reads it collects garbage, at start it copies the block still being written into a fresh one, and a page that reads with nearly all the correction there is gets written again elsewhere. After a faked copy, that data reads as older copies of itself. `delink.py` sends all of those to the driver, which leaves the data where it is. One case is not covered: with a page that cannot be read in the block still being written, the library copies that block elsewhere anyway. Its pages then answer with older copies, without an I/O error. The kernel log says `current_block ecc error` for it. It also raises the `skipped` count in the controller's `refused` file in `/sys`, but so does a weak page, where nothing is lost and the log says `page … is weak: not written again`. Linux sees the disk as read-only.

### Cheip from internal storage

The root is `root.squashfs`, a file on Android's `cache` partition, with a writable layer in RAM: nothing is kept across a reboot, and Android's partitions stay as they are. `cheip/squashfs.sh` makes it from the card image. The commands below start with Android's image in `boot`.

```
bash devices/multilaser-m9s-go/mainline/cheip/squashfs.sh            # -> $HOME/a50/out/cheip/root.squashfs
adb -s <serial> root && adb -s <serial> push <that file> /cache/root.squashfs   # from Android
adb -s <serial> reboot                     # and wait until Android is back, see below
cd devices/multilaser-m9s-go
tablet-revive boot --nand                  # try it from RAM
tablet-revive boot --nand --fallback       # what goes into `boot`, tried from RAM. Wait 2 minutes: an earlier reset ends in fastboot
tablet-revive android                      # flash from Android, so that the battery is checked
tablet-revive pack-boot <the image in `boot` now> <out>/kernel-stub.bin mainline-nand.img
tablet-revive lock <name> --wait -- tablet-revive flash-boot mainline-nand.img --rollback <the image in `boot` now> --mainline --yes
```

The mainline kernel can still see a file as it was before Android wrote or renamed it: it mounts `/cache` without replaying the journal (`ro,noload`), and its driver [missed the latest writes](#started-from-the-partitions-2026-12-25) before `patches/storage/0005`, which the image flashed on 2026-12-25 does not have. Boot Android once more before booting mainline: on 2026-12-25, a kernel booted right after a new `root.squashfs` took the old one's name still ran the old one, and ran the new one after Android had booted again.

The image in `--rollback` has to be what Android needs: on this tablet that is the patched boot image `boot` held before mainline, not the stock one. Without this tool, `fastboot flash boot <image>` does the same from fastboot; from the running system, `tablet-revive shell 'devmem 0x07000118 32 0x5f && devmem 0x7fffff04 32 2 && devmem 0x7fffff00 32 0x44414544'` gets it there.

With `--fallback` the start stub asks the bootloader for fastboot on the next reset before the kernel runs, and only the running system takes that back, a minute after the USB network is up (`cheip/files/a50.start`). A crash or hang before that resets into fastboot, where `flash-boot` or `fastboot flash boot <image>` puts Android back; the system has 5 minutes to get there. `flash-boot --mainline` does so by itself if the new image does not come up. Run it under the lock for the whole flash, as above, and give it at least 15 minutes: it takes any fastboot for a failure.

Measured from RAM with `fastboot boot` (2026-12-24): fastboot came back by itself 13 s after an image whose kernel is garbage or loops for ever, and 311 s after one that runs but never takes the flag back. The kernel meant for `boot` started Cheip from `/cache` with an overlay root; the flag read `0x5f` in the first minute and `0` at 126 s of uptime.

Rebuilt with that day's master (which takes the PMIC's interrupt back when something turns it off) and tried from RAM again: Cheip started from `/cache`, an NMI bit cleared by hand was back within 2 s, and `KEY_POWER` written into the power key's input device woke the screen. The screen turns off about 30 s after the last input (measured on the image before). A real press was not tried on either image ([it was on a later one](#started-from-the-partitions-2026-12-25)).

The image rebuilt after the charge limit's review fixes was tried from RAM the same way (2026-12-24). Cheip started from `/cache`. An end threshold of 50 switched the charger off (register `0x33` read `0x53` from the PMIC) and 100 switched it back on (`0xd3`), both in sysfs and through Cheip's file. The PMIC's interrupt was enabled, and `KEY_POWER` woke the screen again.

The image built on 2026-12-25 with the camera, the 80 % default and no ModemManager at boot was tried from RAM with the kernel meant for `boot`. Cheip started from `/cache` on an overlay root, the flag read `0x5f` at 14 s and `0` at 144 s, the threshold read 80 with the battery full and not charging, `rc-status` listed no crashed service, `wlan0` heard 4 networks, `KEY_POWER` turned the screen off and on, libcamera delivered 10 frames (counted, not looked at) and the log had no kernel error.

`fastboot boot` runs a `uImage` through `bootm`, while `boot` is started with `boota` (the bootloader's environment), so a try from RAM does not prove that an image starts from a partition. A kernel without the stub hung at the logo from `boot` on 2026-12-22. `recovery` is started the same way: `flash-boot mainline-nand.img --partition recovery --rollback <the recovery image> --yes` and then `adb reboot recovery` try a new image with Android still in `boot`.

No Cheip program writes `/sys/power/state`: the power key turns the screen off, the power menu powers off or reboots, and the idle sleep calls a `cheip-sleep` program that the image does not have (read from `cheip-helper`, 2026-12-24). The kernel keeps `CONFIG_SUSPEND`, which `kexec` needs, so writing `mem` there would suspend to idle with the watchdog stopped, and nothing has woken the tablet from a suspend yet. `a50.start` puts `/dev/null` over the file so that not even a root shell asks by mistake (on the tablet the file then reads empty, 2026-12-24). The suspend firmware driver is off.

With no PC plugged in, the system retries the USB link for about 40 s before it takes the address the flag is cleared by (read from its `cheip-usb` script), so a reset in the first two minutes lands in fastboot (such a reset was not tried).

Once `boot` holds mainline, `tablet-revive android` only reboots into mainline. Android goes back with `tablet-revive flash-boot <the old image> --rollback mainline-nand.img --min-battery 0 --yes`. That is meant to work from Android, fastboot and the running system; from the running system it did (2026-12-25, [below](#started-from-the-partitions-2026-12-25)). While mainline is still starting it fails at once: run it again a minute or two later. With the tablet off, or up with USB dead, it needs a person.

### Started from the partitions (2026-12-25)

The image built at `53c4094` (SHA-1 starting `082fc9b4d650`), with a person at the tablet:

- In `recovery` (`flash-boot --partition recovery`, then `adb reboot recovery`), so started by `boota`: Cheip came up from `/cache` on an overlay root, the flag at `0x07000118` read 0, and there was no panic or oops. Two real presses of the power button, seen on the screen and counted in the `axp20x-pek` interrupts: the first woke the blanked screen, the second turned it off. `reboot -f` returned to Android, and the old recovery image went back.
- In `boot`, with `flash-boot --mainline`: "mainline is up at +96s", the flag read 0, no errors at 150 s. The image came up, so the tool's automatic rollback did not run and is still not tried on the tablet.
- Without a PC: cable unplugged, power held until off, powered on. Cheip came up. That start's `/var/log/cheip-usb.txt` went from "not attached" to "no host after 15 s" and "still not attached after rebind", and the script then set the address anyway, which is what the flag is cleared by. The flag read 0 once the cable was back (uptime 177 s). Not tried: a second restart with no cable in between, which would show that the flag was cleared without a PC.

Later that day `flash-boot`, run from mainline with Android's image, took the tablet back: in fastboot after 19 s and Android up after 85 s.

The image with the camera and the 80 % default (`mainline-night.img`, SHA-1 starting `80aa27335186`) was flashed to `boot` on 2026-12-25, between 08:33 and 08:35. Right after, and again over USB 18 minutes into that start, the flag read 0, the root was the overlay, the threshold 80, no service had crashed, the only kernel errors were ramoops lines, `cheip-shell` drew on a KMS plane and `wlan0` heard networks (4 the second time). The running root file's SHA-256 matched the one pushed.

`boot` did not read back whole from the running system: the first 9,371,648 bytes match that image, and 22 of the 23 pieces of 64 KiB from there on read as in the Android boot image `boot` held just before. The boot loader evidently reads the new bytes, since that kernel, with its device tree at the end, runs. So the driver returned old data for what was written last.

The cause is in how the FTL starts, read in the decompiled library (2026-12-25). The block still being written holds the newest pages. The library copies it into a freshly erased block and builds its page map from that copy. The stubs only pretended to erase and write, so the copy was empty, the newest pages were never mapped, and their older copies won. That system's boot log shows one block being erased and then written page by page. `patches/storage/0005` keeps the blocks in place. Run from RAM on the tablet twice the same day, the second time with the rewrite of weak pages redirected too, the translation layer asked for no erase or program at all (the flashed image counted 694 and 698 at its two starts that day), left one block where it was, and the first 10,860,544 bytes of `/dev/nand0p4` had the image's SHA-1, against the old reading from the flashed driver minutes earlier. `/cache/root.squashfs` still read with the right SHA-256 and the log had no filesystem error. No page was weak in the second run, so that redirect has not been seen working. The image flashed on 2026-12-25 has the old driver.

On 2026-12-26 an image with `patches/storage/0005` and the camera [turned the right way](#which-way-up-2026-12-26) (`mainline-camera.img`, SHA-1 starting `c625194a8f84`, built from `8f8e14d` as `boot --nand --fallback` builds it) was flashed to `boot` with `flash-boot --mainline` over the running mainline system, with `mainline-night.img` as the rollback. Mainline was up 95 s after the flash started. Then the flag at `0x07000118` read 0, the root was the overlay, Cheip had started and logged `gc030a front rot 0`, no service had crashed and there was no kernel error. The automatic rollback did not run. The root squashfs on `cache` was not replaced.

### Writing

The disk stays read-only. A restore that needs no hands would have to work with a damaged NAND, and the NAND also holds the bootloader and the FTL's own tables: if a write breaks those, nothing on the tablet can put them back over USB.

## The A50's MMC controller

The vendor tree's `sunxi-mmc-v4p1x`, not the A100's: DMA addresses unshifted, and a 16-bit descriptor size field (the vendor writes a full 32 KiB segment literally). With the A100 entry the first data command never finished; with 15 bits configured, a full segment is written as 0 and read as 64 KiB, and large reads failed with FIFO errors (`cmd 18, RD FE`, 1 MB/s). `patches/0012` has the fix: 128 MB reads in 9.6 s at 50 MHz, 4 bit, no errors.

## Four cores and hang recovery (2026-12-23)

Mainline runs on all four cores. The secondary cores failed to start because the vendor's secure monitor (OP-TEE) leaves `CNTVOFF` unset: the four cores read the same physical counter, but the virtual one was off by 2.1e13, 9.2e18, -1.2e12 and 6.4e9 ticks. Linux picks the virtual timer unless told otherwise, so `patches/smp/` marks the timer `arm,cpu-registers-not-fw-configured`, as the vendor device tree does. The monitor's `CPU_ON` itself works.

The reset watcher that held the second core is gone. The test kernel (`patches/test/`) recovers like this:

| What hangs | What resets the tablet | Log in pstore |
| --- | --- | --- |
| One or more cores, not all | the soft or hard lockup detector panics (`watchdog_thresh=3`) and the panic uses the crash dump | kept |
| Nothing, but the deadline passes (`WATCH_SECONDS`, `tablet-revive kexec`) | a timer on each core panics | kept |
| All four cores with interrupts off, or anything before the watchdog driver starts | the hardware watchdog, after 16 s | lost |

Tested on the tablet (2026-12-23):

- Four busy loops and two writers that check their data across cores ran for over 4 minutes: no mismatch and no kernel warning.
- One core hung with interrupts off (`insmod` of a test module), under that load: `Hard LOCKUP` panic about 8 s later, and Android came back with the log.
- All four cores hung: back in Android 44 s later, through the watchdog.
- Deadline of 5 s: back in Android with `A50 test deadline` in the log.
- `tablet-revive kexec`: the new kernel is up with four cores in 9.5 s, and it finds the watchdog still running, although the old kernel stops it on reboot.
- Cores 2 and 3 taken offline and back 20 times in a row (`cpu/online`), on the build with everything merged: all four cores came back, with no kernel error.

Moving the watcher to the arisc coprocessor does not work: its SRAM at `0x00100000` is secure (it reads as zeros from Linux), and it is not among the regions OP-TEE's register calls (`0xB2000011`, `0xB2000012`) reach. Trying to read it through them hung the calling core.

## First mainline boot (2026-12-22)

The kernel (7.4.0 with `patches/test/`) runs to userspace on the tablet and starts `/init`. From the log it keeps in pstore:

- Memory: 1 GiB at `0x40000000`, the reserved regions from the SoC dtsi (secure monitor, arisc, ramoops, the bootloader's framebuffer) and the CPU at 1008 MHz (`pll-cpux`), DDR at 1056 MHz, PSCI 0.2 from the firmware.
- `simpledrm` takes the bootloader's framebuffer (`fb0`, 128x37 text console), the sunXi pin controllers and the watchdog probe, the 16550 UART at `0x05000000` registers as `ttyS0`, and the PMU counters work.
- USB: the OTG controller probes as `musb-hdrc.1.auto` with the A100-style PHY driver. A configfs gadget (CDC ACM) enumerates on Windows as a COM port 14 s after `adb reboot recovery`, and busybox's shell on it runs `uname`, reads `/proc` and debugfs. `reboot -f` returns to Android with the log kept.
- The first attempt panicked in `early_alloc`. The cause was in the SoC dtsi: `standby@40020000` (2 KiB) was `no-map`, which splits the first 2 MiB of RAM, and ARM needs the first section whole for its early page tables. A plain reservation is enough. Fixed in `patches/0004`.

- The SD power switch was on the wrong pin. The device tree said PF7, which the A50 doesn't have (PF stops at PF6), so gpiolib found no pin range and deferred forever ("setup of GPIO (default) failed: -517"). The stock tree's `card-pwr-gpios` is PH11 and the vendor driver drives it low to power the card (no `ctl-spec-caps` high-active flag); with that, `sunxi-mmc 4020000.mmc` probes ("Got CD GPIO") and `mmc0` exists. No card was in the slot then; it works since (see [the system on the SD card](#the-system-on-the-sd-card)).

- **Touch (2026-12-22):** the GSL1680 loads its firmware and registers as an input device (`patches/0009`; the chip ID reads `0xB4820000`). Two things had to be fixed. The pin driver numbered its four external-interrupt banks 0 to 3, but the registers sit at `0x200 + port * 0x20` (hardware banks 1, 5, 6, 7 for PB, PF, PG, PH; the vendor driver's `irq_bank_base`), so the PH8 touch interrupt and the PF6 card-detect one were written to banks that don't exist: found by dumping the registers (PF6 showed as pending at `0x2b4` while its setup sat at `0x220`). Fixed in `patches/0003`; the touch interrupt now counts. And the first I2C transfer after boot ends in a bus error on this controller, which failed the probe; `patches/0010` lets the I2C core retry once (Armbian patches the FT5x06 driver for the same [symptom](https://github.com/armbian/build/pull/11294)). The vendor's firmware blob goes into the initramfs from the private backup (`TOUCH_FIRMWARE`), never into this repository. Verified with fingers: 8 touches gave 267 positions and 488 interrupts, X from left to right and Y from top to bottom. The raw space is 960 x 640, from the vendor's own config array in `gslX680new.ko` (`gsl_config_data_id_1680_7inch`: `drv_num` 15 and `sen_num` 10, each times 64, which the vendor driver scales to the 800 x 480 of the stock tree and then exchanges X and Y); the corner taps agreed. The vendor's smoothing and edge correction (`gsl_point_id.c`) is not in mainline.

- **PMIC (2026-12-22):** the AXP223 answers on the R_RSB bus from the mainline kernel and its 20 regulators register with their live voltages and states (`/sys/class/regulator`): `dcdc1` 3.3 V, `dcdc5` 1.5 V (the DRAM), `aldo1` 1.8 V, `aldo2` 2.5 V, `dc1sw` on (the LCD supply), `ldo_io0` (the touch supply) off until the touchscreen driver turns it on at 3.3 V. The pieces: `patches/0007` (the PRCM clock unit, a copy of the A100 one with the RSB gate at `0x1bc`) and `patches/0008` (r_ccu, r_rsb, the PMIC node). The vendor kernel never touches this bus from the ARM side (the arisc firmware does), so the register layout came from the arisc code: it is the A23 one, and the controller's interrupt is SPI 96, found by running a transaction with the interrupt enabled and diffing the GIC pending registers (the vendor tree's 140 is a PMU interrupt here). Its interrupt came a day later, see [Battery, charging and power key](#battery-charging-and-power-key-2026-12-23). The stock tree's rails: `vcc-ctp` is `ldo_io0` (3.3 V), `vcc-lcd` is `dc1sw`, `vcc-wifi` and `vcc-wifi-io` are `dldo3` and `dldo2`, `vcc-sdc` and `vcc-nand` hang on `dcdc1`.

Not working yet, from the same logs: no power supply class (added [later](#battery-charging-and-power-key-2026-12-23)), no thermal zone (added since, see [Temperature and CPU speed](#temperature-and-cpu-speed-2026-12-23)); no display driver yet (added since, see [Display](#display-2026-12-23)).

## First results (2026-12-22)

On the tablet, with the battery above 90 %:

- **Test kernel in `boot` (zImage + device tree):** the tablet stays on the Multilaser logo and never appears on USB, not even after a power cycle. Nothing from the kernel reached the screen. Getting back needed the fastboot key combination and `fastboot flash boot`. The bootloader did get past its own fastboot and started something; whether the kernel ran at all is unknown.
- **Probe in `recovery` (its code is in the git history):** `adb reboot recovery` makes the bootloader run it. The bootloader jumps to `0x40008000` in SVC mode with the MMU and caches off, `r0 = 0`, `r1 = 0xffffffff` and `r2` pointing at a valid device tree (first word reads `0xedfe0dd0` little-endian, the `d00dfeed` magic). Read from a photo of the screen, so the digits are best readings: MIDR `410FC075` (Cortex-A7 r0p5), SCTLR `00C5087A`, CNTFRQ `016E3600` (24 MHz, set by the bootloader), ID_PFR1 `00011011`, ID_MMFR0 `10101105`, stack `40FFFF48`.
- **The framebuffer is not plain ARGB.** The probe painted red, green and blue bands and black digits; the screen showed cyan, lime green and yellow bands, with the digits in green. The pixel words behave as if the layer is not `a8r8g8b8` as the device tree says (a byte-pattern chart and a read of the display engine's layer registers are what settles it; see the next point). The first kernel's `simple-framebuffer` node needs the right format and may also be writing to the page that is not scanned out (the buffer is two screens tall).
- **Reading the display engine's registers from the probe hangs the bus:** two versions that did it were reset by the watchdog after 16 s. The base used was `0x01100000` (mixer 0, as on the A64).
- **A watchdog-armed probe brings Android back by itself.** Armed at entry (16 s) and held for 45 s: Android was back 99 s after `adb reboot recovery`, with nobody touching the tablet. The probe must arm the watchdog first; a kernel image needs the same stub.
- **pstore is no way to read results.** It was empty after the probe's watchdog reset and after a plain `adb reboot`, even with marker lines written to `/dev/kmsg` first; `ro.recovery_id` did change when `recovery` was reflashed, so the flash itself works. `/dev/mem` does not exist in the stock kernel (`# CONFIG_DEVMEM is not set`). The earlier plan to read the boot log back from `/sys/fs/pstore` does not work here.
- **The bootloader's choices come from an RTC register.** The vendor kernel's reboot hook (`rtc-sunxi.c`) writes one byte there before resetting: `0x5C` boots `recovery`, `0x5F` fastboot, `0x5A` `efex` (the boot ROM's USB mode, `1f3a:efe8`), `0x59` debug. The bootloader's saved environment boots `boot` normally and `recovery` for `0x5C`; the key range for fastboot is 2 to 8 and for recovery 16 to 19 on its ADC input (Volume − is fastboot; the recovery key was not tried).
- **Safe experiment loop:** put the image in `recovery`, keep `boot` stock, start it with `adb reboot recovery`. If it hangs, the watchdog (armed by the image) resets into Android.

## Debug channel: FEL (decided 2026-12-22)

Photos of the screen and the watchdog's return time are too slow and need a person. The chosen replacement is FEL, the boot ROM's USB mode, which the vendor kernel's reboot hook can request in software (`adb reboot efex` writes `0x5A` to the RTC register at `0x07000118`; the boot0 image has the strings "jump fel" and prints the RTC value it reads).

The loop it was meant to allow (what happened is below):

1. `adb reboot efex`; the tablet shows `1f3a:efe8`.
2. Run the stock `fes1` (the `eGON.BT0` image in the firmware pack, `10_FES_1-...fes1.fex`) from SRAM to bring up DRAM, then `tablet-revive fel write` the kernel, device tree and a small start stub into it and `exec`.
3. The start stub arms the watchdog (16 s) and sets the `efex` flag first, so a hung kernel resets straight back into FEL.
4. `tablet-revive fel read` pulls the kernel's log buffer (its address comes from `System.map`; `CONFIG_LOG_BUF_SHIFT` sets the size) out of DRAM, if DRAM survives the reset. That is the main unknown.
5. `tablet-revive fel reset` returns to Android.

### FEL results (2026-12-22)

**It works: `fes1` brings the 1 GB of RAM up over USB, and the boot ROM keeps answering.** Sequence, all from the PC, nothing flashed:

1. `adb reboot efex`. The tablet shows `1f3a:efe8` once Windows has bound WinUSB (manual-steps.md row 9; the admin prompt is the user's to accept). The version block reads `AWUSBFEX soc_id 0x1755 protocol 1 scratchpad 0x27e00`. The RAM is not initialised yet (`0x03001010` bit 31 is clear).
2. `tablet-revive fel write 0x28000 <fes1.fex>` (39,712 bytes, read back and compared), then `fel exec 0x28000`. `fes1` pushes `lr`, clears its 8-byte BSS, runs the DRAM init and returns to the boot ROM. Afterwards `0x03001010` is `0xb8002b00` and `version` still answers.
3. Five 1 KB patterns written at `0x40000000`, `0x50000000`, `0x60000000`, `0x70000000` and `0x7ffffc00` read back identical, so all 1 GB is there and nothing aliases.

What reading the code showed (so the next step is not a guess):

- The boot ROM (dumped over FEL, 46 KB of code from address 0) runs in SVC mode with the MMU and caches **off** (`SCTLR 0x00c50878`), IRQs enabled, stack at `0x57c08`, its data at `0x56200..0x58f08`. Its IRQ-mode stack is `0x21400` growing down into `0x20000`, and another stack tops out at `0x37ffc`. A routine run with `fel exec` reported `MIDR 0x410fc075` (Cortex-A7), `VBAR 0`. The kernel therefore needs no cache or MMU handling from a start stub, only `cpsid if`, `r0=0`, `r1=~0`, `r2=DTB`.
- The `scratchpad` address in the version block (`0x27e00`) is a 512-byte area for code that `fel exec` runs, so it is safe to write there. `fes1`'s header says load at `0x28000` (`ret_addr 0x3f210`, `run_addr 0x28000`), which is what PhoenixSuit does; `0x28000..0x31b28` is free. Do not write below `0x21400` (see the first mistake below).
- boot0 decides on the RTC register `0x07000108`: `0x5aa5a55a` is "early jump to FEL" before any RAM setup (what the `0x5A` byte at `0x07000118` leads to), `0x5aa55aa5` is crash dump mode. The arisc firmware (`scp` in the boot package, OpenRISC, readable with `or1k-elf-objdump -EB` after swapping each 32-bit word) handles message `0x95`, which the secure monitor sends for `smc 0x83000095`: it writes `0x5aa55aa5` to `0x07000108`, puts the DRAM in self-refresh, resets the system, waits for boot0's `0x5aa55aa6`, brings the DRAM back and writes `0x5aa55aa7` to `0x0700010c` and `0x07000108`. boot0 then jumps to FEL (`bx 0x20`) with the DRAM alive. Not tested end to end: calling it from the bare-metal probe reset the tablet twice but no persistent FEL appeared. It is not needed any more now that `fes1` works.

Three of the four times the link looked wedged it was my own bug. I had added `clear_halt` on the USB endpoints; that resets only the host's data toggle, so the boot ROM drops the first transfer of the next run. Without it, `version`, reads and writes in separate processes all work. The first failure was real: writing `fes1` to `0x20000` smashed the boot ROM's IRQ stack. Either way, the way out is a power cycle (hold power 10 to 15 s); a USB replug did not help.

DRAM does not keep its contents across a watchdog reset, so the log cannot be read back this way (next section).

### The log channel that works: ramoops, crash dump, pstore (2026-12-22)

What did not work, so nobody repeats it: the RAM is lost across an ordinary watchdog reset (a pattern written from FEL was gone after the reset and a second `fes1`; a kernel panic on the stock kernel leaves nothing in pstore either), and boot0 does not stay in FEL after the crash-dump request (the arisc resets the tablet within 2 s, boot0 boots Android normally).

What works: the crash-dump request (`smc 0x83000095`) does keep the RAM. A bare-metal probe in the `recovery` slot wrote a message into the ramoops console zone (`0x48126000`: the stock kernel's ramoops is `0x48106000`, size `0x60000`, `record-size`, `console-size` and `pmsg-size` each `0x20000`, so one dmesg zone, then console, then pmsg), made the call, and after the reset Android's `/sys/fs/pstore/console-ramoops-0` held exactly that text. The persistent-RAM header is `u32 0x43474244`, `u32 start`, `u32 size`, then the bytes. Loop: flash the image to `recovery` (`tablet-revive flash-boot --partition recovery`), `adb reboot recovery`, wait for Android, read the file over adb. Calling the same request from a module on the running Android kernel did not keep the RAM (pstore empty afterwards), probably because the arisc's own DRAM check fails while other CPUs are writing; not investigated.

`tablet-revive fel` stays useful for what does not need the vendor firmware: bringing the RAM up with `fes1`, then reading and writing it over USB. Loading a kernel that way was dropped once it could be booted from RAM with `fastboot`; the log channel above needs the recovery-slot path.

## Checked and not checked

Checked on the PC:

- Register offsets, bit fields, parents, gates and resets of every clock in the driver against the vendor `clk-sun8iw15.[ch]` and `sun8iw15p1-clk.dtsi`; the comparison against the A100 driver found 70 offsets in common.
- Addresses and interrupt numbers of the SoC node against the device tree the bootloader gave the running stock kernel (read on 2026-12-22): GIC, timer (24 MHz, PPI 13, 14, 11, 10), PMU, pinctrl (banks PB, PF, PG, PH on SPI 58 to 61), MMC 0 to 2 (SPI 38 to 40), UART 0 to 4 (SPI 41 to 45), I2C 0 to 2 (SPI 34 to 36), USB (SPI 53 to 57), watchdog, GPU (SPI 62 to 68), DMA, and the reserved ranges.
- The kernel image, the appended-device-tree path and `init` boot under QEMU's `orangepi-pc` (a different SoC with the same Cortex-A7 core).

Settled since the first boot: the CPU, PSI, AHB3 and APB muxes are two bits wide with four parents, as the A50 datasheet says (the driver had three bits and a fifth parent; `patches/0002` follows the datasheet, and the live registers agreed); the microSD slot works; the log of a dead kernel reads back from Android through ramoops.

Still not checked:

1. Which pads carry the debug UART (PB9 and PB10 per `sys_config.fex`, PF2 and PF4 are the other option in the pin table): no serial adapter has been tried.
2. The DMA controller (`sun50i-a100-dma` is the closest match) has only moved audio, see [Sound](#sound-2026-12-23).

## Display (2026-12-23)

`patches/display/` drives the panel with mainline's `sun4i-drm` (mixer 0, TCON TOP, TCON LCD0), `panel-simple` and `pwm-backlight`. No new driver was needed: new compatibles with their per-chip settings, a panel entry, one clock rename and the device tree.

Checked by eye on the tablet with `tablet-revive pattern --cycle`: colour order, a steady full-screen picture, and the backlight at full, low and off. The text console reads well too. The TCON runs at 288 MHz for a 48 MHz pixel clock, the display engine at 300 MHz, and `dmesg` has no DRM errors.

- The card is not `card0`: `simpledrm` still holds the first number when `sun4i-drm` allocates its own. It is `card2` since the [GPU](#gpu-2026-12-23) took `card1`.
- The connector reads `Unknown-2`, because mainline `sun4i` sets no type for parallel panels.

## Battery, charging and power key (2026-12-23)

`patches/power/` gives the AXP223 its interrupt. The PMIC's IRQ pin is the A50's NMI pin, and the R_INTC at `0x07021000` passes it to GIC SPI 84. Evidence:

- The vendor's arisc firmware source ([radxa/allwinner-arisc](https://github.com/radxa/allwinner-arisc), `plat-sun8iw15p1`) has the R_INTC at that address and maps its NMI to interrupt 116 (SPI 84). It maps RSB to 128, the SPI 96 measured before.
- Stock Android lists `axp22x_irq_chip` on GIC interrupt 116.
- On the tablet, a PMIC timer interrupt latched in the R_INTC and set SPI 84 pending; the NMI enable bit gates it.

The arisc keeps running under Linux and uses the same controller: its ENABLE words read `0x04`, `0x60` and `0x02` (its timer, wake sources and mailbox). Both mainline drivers for this block write a whole word, so `irq-sun6i-r.c` gets an A50 variant that only sets the NMI bit in ENABLE and in MASK. MASK hides the NMI from the arisc and leaves the GIC line alone.

The line can still be lost. On 2026-12-24 a running system gave no event for the power key: ENABLE read `0x4`, without bit 0, and setting that bit delivered the waiting press. What clears it is not known. The arisc's firmware (disassembled) has its own handler for the NMI, which disables it until the ARM side sends message `0x52`, and Linux sends none; MASK should keep that handler from running. So `patches/suspend/0007` checks ENABLE and MASK once a second, sets the bits again and logs what they read (`NMI lost` in `dmesg`). Both bits clear there points at the arisc's handler or a write to both words; `MASK` still set points at a write to `ENABLE`, as far as `MASK` does what it should. Run on the tablet (2026-12-24, test kernel): with ENABLE's bit 0 cleared by hand, it was set again within 3 s and `dmesg` had `NMI lost (ENABLE 0x4, MASK 0x1)`. On 2026-12-25 it caught one that happened by itself, 11.9 s after a boot of a test kernel with `cpu-sleep` enabled: ENABLE `0x4`, MASK `0x1`, so something writes `ENABLE`.

Mainline's AXP drivers do the rest: `/sys/class/power_supply` has `axp20x-battery`, `axp20x-usb` and `axp22x-ac`, and `axp20x-pek` is the power key. On the same charge, mainline read 99 %, charging, 4.195 V, and Android a few minutes later 99 %, charging, 4.173 V.

Tested by hand on the tablet: one short press gave `KEY_POWER` down and up, 0.19 s apart, pulling the USB cable raised the VBUS removal interrupt and turned the battery to `Discharging`, and plugging it back raised the VBUS plug-in interrupt and returned it to `Charging`.

Charging: the boot loader leaves the PMIC at 1350 mA. The stock configuration asks for 750 mA while running (`pmu_runtime_chgcur`) and 1350 mA suspended or off, so the device tree describes the battery with that one current. On the tablet, `0x33` went from `0xd7` to `0xd3` and `constant_charge_current` reads 750000; `0x30`, `0x31` and `0x34` to `0x36` are unchanged. The kernel also writes the ADC enable (`0x82`) and the interrupt enables (`0x40` to `0x44`). Nothing raises the current back to 1350 mA for suspend or power-off.

Don't add `regulators` nodes for the other rails without `regulator-always-on`: the kernel switches off a rail it knows about and nothing uses.

## Battery protection (2026-12-24)

`patches/charge-limit/` stops the battery below full while a charger stays plugged in, through the kernel's standard files in `/sys/class/power_supply/axp20x-battery` ([ABI](https://www.kernel.org/doc/Documentation/ABI/testing/sysfs-class-power)):

| File | What it takes |
| --- | --- |
| `charge_control_end_threshold` | 50 to 100: charging stops here, 100 is off. Below 50 reads back as 50 |
| `charge_control_start_threshold` | charging starts again below this; 5 under the end one unless set under it |
| `charge_behaviour` | `auto`, or `inhibit-charge` to keep the charger off |

```
echo 80 >/sys/class/power_supply/axp20x-battery/charge_control_end_threshold
```

The Cheip image stops at 80 % by default. For another level, write the number to `~/.local/share/cheip/charge-limit` (`cheip/files/a50.start` applies it within 10 s); `100` is off. Cheip 0.6.40 has no setting for it.

**Why the driver does it.** The AXP223 has no threshold: it can only switch its charger off (register `0x33`, bit 7) or charge to another voltage, 4.1, 4.2, 4.22 or 4.24 V (datasheet 1.1), of which mainline offers 4.1 and 4.2. Charging to 4.1 V needs no software, but it is a single step of unknown percentage. So the driver reads the fuel gauge every 30 s and flips the switch. A service could do the same through `charge_behaviour` alone, with the level in a file of its own, where UPower could not set it. UPower also needs a `CHARGE_LIMIT` entry in its hardware database before it offers a limit here: its default one matches only computers with DMI (UPower 1.91.6, `rules/60-upower-battery.hwdb`).

The limit lives in the running kernel only:

- Every boot starts at 100, so something has to set it again (on the Cheip card, `a50.start`).
- Nothing holds it while powered off, in the boot loader or in stock Android.
- While suspended nothing watches the gauge and the charger stays as it was, off if the limit was holding. The tablet doesn't suspend yet.
- Shutdown, reboot and unbind turn the charger back on. A reset that skips them (a panic, the watchdog) leaves it off: the boot loader doesn't turn it on, but Android and this kernel do (checked, below).

Checked on the tablet on 2026-12-24, with the test kernel from RAM and a USB port as the charger:

- End threshold 90 at 100 %: register `0x33` went from `0xd3` to `0x53` (bit 7 is the charger's switch), with 0 to 2 mA in or out of the battery. At 100 it went back to `0xd3`, and charged at 641 mA.
- From 97 % with the end at 99: it charged at about 650 mA, and within 30 s of the gauge reading 99 the driver had switched the charger off, with no command.
- `charge_behaviour` refused `force-discharge`, `7` and a made-up word; an end of 101 was refused and 30 read back as 50.
- A forced reset (a panic) with the limit holding: the next boot of this kernel, with no other system in between, found `0x57`, so the boot loader had changed the current and left the charger off. After the same reset into Android, the next boot found `0xd7`: on.

With the battery at 99 % and the end at 50, `status` read `Discharging` at -1 mA, and `Charging` again once the end was back at 100 (2026-12-24).

Not checked: charging again after the level falls below the start threshold (it takes an hour of draining), the shutdown hook, and the Cheip card's file (no working card). With Cheip from RAM, 60 in that file set the end to 60 and 100 set it back.

To drain the battery on the bench without unplugging, raise the USB supply's `voltage_min` to 4700000 and load the CPU: the PMIC then draws less and the battery gave about 350 mA. `input_current_limit` can't do it: on this PMIC every value written selects "no limit" (the driver's table ends in -1, which is below any request).

## Sound (2026-12-23)

`patches/sound/` drives the A50's internal codec with mainline's A64 drivers: `sun4i-i2s` for the codec's I2S controller, `sun8i-codec` for the digital part, and a new A50 variant in `sun50i-codec-analog` for the analog part, which on the A50 sits inside the codec block (`0x050967c0`) instead of in the PRCM. The card is a `simple-audio-card`, and the speaker amplifier a `simple-audio-amplifier` on PH5. The register layout and the power-up order come from the vendor's [`sun8iw15-codec.c`](https://github.com/CrealityTech/sonic_pad_os), the interrupts from the datasheet (`Audio Codec` is SPI 27, jack detect `Audio Codec_DET` SPI 26).

The speaker and the microphone work, and the test tones were heard by ear (2026-12-23). Measured from a cold boot, the microphone records a 1 kHz tone from the speaker at amplitude 8284, against 2 in silence. PH5 is high while something plays and low when idle.

The speaker is fed by the right channel only, so a sound on the left channel alone is silent on it. On the build with everything merged (2026-12-23), a stereo 1 kHz tone recorded at amplitude 16437, against 0 to 2 in silence; the same tone on the left channel alone recorded 0. A later check that read silence had played a mono file, which reaches only the left channel.

```
docker.sh bash initramfs/tinyalsa.sh $HOME/a50/out      # static tinymix, tinyplay, tinycap
tablet-revive push <out>/tinymix /dev/tinymix           # same for tinyplay, tinycap and a WAV
tablet-revive shell 'chmod +x /dev/tiny*'               # the rest runs in `tablet-revive shell`, from /dev

# speaker (the digital volumes start muted; 160 is 0 dB)
tinymix set 'AIF1 DA0 Playback Volume' 160 160
tinymix set 'DAC Playback Volume' 160 160
tinymix set 'AIF1 Slot 0 Digital DAC Playback Switch' 1 1
tinymix set 'Headphone Playback Switch' 1 1
tinymix set 'Headphone Playback Volume' 57              # 0 to 63, 1 dB steps; stock Android uses 63
tinyplay /dev/tone.wav                                   # stereo: the speaker takes the right channel

# microphone, on MIC3
tinymix set 'AIF1 AD0 Capture Volume' 160 160
tinymix set 'ADC Capture Volume' 160 160
tinymix set 'Mic2 Source' MIC3
tinymix set 'Right ADC Mixer Mic2 Capture Switch' 1
tinymix set 'AIF1 Data Digital ADC Capture Switch' 1 1
tinymix set 'AIF1 AD0 Stereo Capture Route' 'Reverse Stereo'
tinycap /dev/rec.wav -c 2 -r 48000 -b 16 -t 2            # -c 2 while a stereo file plays; both channels carry the mic
```

- The Cheip card applies these at boot ([`cheip/files/a50.start`](cheip/files/a50.start)), with the headphone volume at 50, and maps the shell's Master slider to it ([`a50.alsa`](cheip/files/a50.alsa)).
- There is only a right ADC, so without `Reverse Stereo` a mono recording is silent.
- Test sound from a cold `boot`, not `dev`: kexec leaves the codec's registers as they were, while the new kernel assumes reset values.
- Mono needs two I2S slots on both sides: the card's `dai-tdm-slot-num = <2>` for the CPU side (without it, mono ran at half rate) and `0012` for the codec (without it, a mono recording kept only its upper 8 bits). With both, a mono recording of a tone read 16593 in all 16 bits (2026-12-23). `0012` also changes mono on the driver's other boards (A33, A64); it was measured only on this tablet.
- To hear a mono file on the speaker, set `AIF1 DA0 Stereo Playback Route` to `Sum Mono` with `amixer`, which sets both sides; `tinymix` sets only the left one of a two-sided route. A recording and a playback running together need the same number of channels.
- Headphones (`0007` to `0011`): the codec detects a plug by itself (`Audio Codec_DET`, SPI 26, no GPIO). `sun8i-codec` reports it as `SW_HEADPHONE_INSERT`, and `simple-audio-card` turns the speaker off while it is in (`hp-mute-pins`). Mainline's jack code in `sun8i-codec` never ran, because nothing set the jack type. No headset microphone: the A50 variant has no headset bias. The jack's input device is there after a cold boot (2026-12-23), and detection was checked by hand (2026-12-24).
- Not done: the 160 ms the vendor driver waits after enabling the amplifier, so the start of a sound may be clipped (not measured).

## Wi-Fi (2026-12-23)

The chip is an XRadio XR829 (SDIO `0A9E:2282`) on the second MMC host. `patches/wifi/` takes its wiring from the stock tree: power from the PMIC (`dldo3`, and `dldo2` for the I/O lines and port G), reset through `mmc-pwrseq-simple` (PL5 `wlan_regon`, PL7 `chip_en`) and PL6 (`wlan_hostwake`) as its interrupt.

Mainline has no driver for it. `wifi/` builds the vendor driver out of tree, as TaterLi ported it to mainline's `mac80211` on Linux 6.18 ([repository](https://github.com/nickfox-taterli/yuzuki-chameleon-linux-6.18.29) at `313eb63`, [notes](https://www.taterli.com/11069): station and access point tested on an H616 board). Five patches go on top: power and interrupt from the device tree, the 7.4 API changes, a log with only errors and warnings, a locally administered MAC address allowed, and the scan lock released when the interface goes away during a scan (without that, a NetworkManager restart left the driver hung, and no scan or restart worked again until a reboot; 2026-12-23). 802.11n is off, as at that commit; the author found only MCS0 stable on their board.

Not chosen: [YuzukiHD/Xradio-XR829](https://github.com/YuzukiHD/Xradio-XR829) (the older vendor driver, with its own copy of `mac80211`), [fifteenhex/xradio](https://github.com/fifteenhex/xradio) (XR819 only), and mainline `cw1200`. The XR819 is being added to `cw1200` ([series v3](https://lkml.iu.edu/2612.0/04858.html), 2026-12-02). Once the XR829 follows, that is the way upstream.

Tested on the tablet on 2026-12-23: the SDIO function `0A9E:2282` appeared, the firmware loaded, `wlan0` came up and a scan heard 2 networks (-26 and -27 dBm, both on 2447 MHz), as many as Android lists in the same spot. It joined a WPA2 network the same day: DHCP, DNS and 10 of 10 pings of 1400 bytes to the internet. That network's router answers pings to itself with "destination unreachable", so test against something past it. Two public servers each delivered 10 MB within 10 s, with no receive or transmit errors (802.11n is off).

The chip needs the 32 kHz clock, against which it measures its 24 MHz reference ([datasheet](../README.md#manuals-and-protocols) §4). With the RTC's output gated (`LOSC_OUT_GATING`, `0x07000060` = 0) and the module power-cycled, the firmware never woke (`-110`). The first test only worked because Android had left the output on, so `patches/wifi/` adds the RTC and hands its `osc32k-out` to the power sequence. With those patches, a kernel started by `kexec` with the output gated turns it on again, and `wlan0` comes up.

The chip's efuse holds no MAC address, so the driver makes one up at each load (`DC:44:6D` and three random bytes). The module's `macaddr` parameter sets a fixed one: the Cheip card derives a locally administered address from the A50's chip ID (the SID words at `0x03006200`), so it stays the same across boots and card writes, and tells NetworkManager not to use a random one while scanning.

The driver and its test userland go to the tablet's RAM; the firmware (`boot_xr829.bin`, `fw_xr829.bin`, `sdd_xr829.bin`) comes from the private backup and is not in this repository: `wifi/build.sh` reads it from `$HOME/tablet-private/multilaser-m9s-go/xr829/`, or `XR829_FIRMWARE`.

The chip often misses its start: `mmc1: Failed to initialize a non-removable card`, and no SDIO function appears. On the first mainline day this was about 1 in 12 cold boots (1 of 12 with `patches/xr829-bt`, 1 of 11 without). Later it was most boots from Android (8 in a row once, with Android's own Wi-Fi working in between). The cause is not known.

What brings it up is restarting the port while the chip's Bluetooth reset is held, which the Cheip card does at boot when the chip is missing, before it loads the Wi-Fi driver and starts its Bluetooth loader ([`a50-bluetooth`](cheip/files/a50-bluetooth)), and `wifi/scan.sh` on the test kernel. By hand:

```
rf=/sys/class/rfkill/rfkill0/soft     # the one named "bluetooth", not hci0's
echo 0 > $rf; sleep 1; echo 1 > $rf           # released, then held
echo 4021000.mmc > /sys/bus/platform/drivers/sunxi-mmc/unbind; sleep 1
echo 4021000.mmc > /sys/bus/platform/drivers/sunxi-mmc/bind; sleep 2
echo 0 > $rf
```

Checked on the tablet on 2026-12-23: 5 boots from Android in a row missed the chip, and these lines (without the first release, which a fresh boot does not need), run by hand on the test kernel, brought it up in all 5. The final script, with `insmod` standing in for `modprobe` and the port removed by hand to force the retry, gave `wlan0` and `hci0` on the test kernel, with Bluetooth on or blocked. It has not run from the card image yet, and 10 later boots in a row did not miss. A boot on 2026-12-24 then missed on its own (`Failed to initialize` at 2 s): the retry in `wifi/scan.sh` found the card at 60 s, and `wifi-join` then reached the internet with no ping lost. After one of them `wlan0` heard 4 networks and Bluetooth 9 devices. Restarting the port alone does not help (3 tries on one boot), and neither does holding Bluetooth in reset from boot (`default-blocked` in the device tree): the reset has to be released and then asserted. Once up, the chip stayed up over 20 more port restarts.

Counted again on 2026-12-25, with each boot started from Android by `tablet-revive boot`, Cheip from internal storage and a scan at 45 s of uptime:

| Image | First try missed | `wlan0` up | Networks heard |
| --- | --- | --- | --- |
| Before the camera | 1 of 8 boots | 8 of 8 | 4 in each |
| With the camera and the 80 % default | 0 of 20 boots | 20 of 20 | 4 in each |

Nothing about Wi-Fi changed between the two, so the second row is no fix: the retry at boot is what recovers a miss. The one miss was on the only boot whose Android had been up for long (587 s, against 72 to 110 s for the other 27), which is one case and not looked into. Earlier the same night, 2 of 10 boots of the test kernel from Android missed, and both times restarting the port alone did not find the chip, while restarting it with Bluetooth held in reset did.

On the Cheip card the driver and firmware are part of the image and load at boot; join a network with `tablet-revive wifi-join`, which saves it in NetworkManager, or from the shell's settings (not tried). On the test kernel:

```
bash devices/multilaser-m9s-go/mainline/docker.sh bash build.sh   # the kernel, in Linux or WSL
bash devices/multilaser-m9s-go/mainline/wifi/build.sh             # -> $HOME/a50/out/wifi/wifi.tar
tablet-revive boot devices/multilaser-m9s-go/mainline             # stays in RAM, the card untouched
tablet-revive push <path to wifi.tar> /wifi.tar
tablet-revive shell --file devices/multilaser-m9s-go/mainline/wifi/scan.sh
tablet-revive wifi-join devices/multilaser-m9s-go/mainline        # asks for the network and password
```

## Temperature and CPU speed (2026-12-23)

`patches/thermal/` adds the temperature sensor (sensor 0 is the CPU's, sensor 1 the GPU's) and scales the CPU between 480 and 1512 MHz with `cpufreq-dt` and the `schedutil` governor.

The CPU is supplied by the AXP223's DCDC3 (`regulator3 = "axp22x_dcdc3 none vdd-cpua"` in the stock `sys_config`; the arisc source says `SOC->CPU0_VDD = PMU->DCDC3`). The stock kernel asks the arisc coprocessor for each frequency change, and the arisc changes the voltage only when asked ([`dvfs_service.c`](https://github.com/radxa/allwinner-arisc)), so under mainline Linux drives DCDC3 itself. The pairs are `opp_l_table0` of the stock device tree; the running stock tablet had 940 mV at 1200 MHz.

| MHz | 480 | 720 | 816 | 1008 | 1200 | 1368 | 1416 | 1512 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| mV | 800 | 880 | 880 | 880 | 940 | 980 | 1040 | 1040 |

- The regulator is limited to 800 to 1040 mV and waits 500 µs after a raise (the vendor waits 40 µs per 20 mV step).
- The boot loader leaves the AXI clock at half the CPU clock. The vendor runs every point at a third, so the clock driver sets that; at 1512 MHz it is 504 MHz instead of 756.
- A reset at 800 mV still boots: boot0 starts at 408 MHz, and u-boot sets DCDC3 to 900 mV before it raises the clock to 1008. `opp-suspend` makes a reboot move to 1008 MHz first (from the code, not traced).
- Trips: at 75 °C the clock is capped at 1416 MHz, at 85 °C at 1200 and then 1008, at 95 °C at 816 and lower; 110 °C shuts down. The vendor turns cores off at 95 and 105 °C instead.
- The sensor has the H6's registers, interrupt SPI 1 and the vendor's conversion (`(2794000 - 1000 * reg) / 14882`). The eFuses hold each sensor's reading at the factory temperature (24.0 °C on this tablet), which corrects both by about -9.5 °C. Not compared against a thermometer.

Checked on the tablet from a cold `boot`:

- Each frequency ran at its voltage, and a hashing job's time fell with the clock (10.8 s at 480 MHz, 3.5 s at 1512).
- 7,681 random frequency changes under load on four cores: no wrong checksum and no kernel error.
- Lowering each passive trip below the current temperature capped the clock at 1416, 1008 and 480 MHz; restoring the trips lifted the cap. The CPU never got to 75 °C on its own.
- Under CPU load sensor 0 read 61 °C and sensor 1 54 °C.
- The voltage is raised before the clock and lowered after it (`drivers/opp/core.c`); not traced on the tablet, the kernel has no ftrace.

### Temperature and battery current (2026-12-23)

"Before" is the same kernel with the sensor but without the frequency patches (1008 MHz at 900 mV, AXI at half). Both booted from RAM one after the other. USB stayed plugged with its input limited to 500 mA, so the battery took what was left (positive) or supplied the rest (negative); the absolute values depend on the port, the difference between the kernels does not. Screen on at the same brightness. Mean of the last minute of 3.5 to 4 minutes, idle or hashing 16 MB blocks on four cores.

| | CPU temperature | Battery current | Clock | Work done in 4 min |
| --- | --- | --- | --- | --- |
| Idle, before | 36.7 °C | +111 mA | 1008 MHz | |
| Idle, after | 35.5 °C | +119 mA | 480 MHz | |
| Loaded, before | 46.1 °C | +4 mA | 1008 MHz | 1,121 blocks |
| Loaded, after | 61.0 °C | -167 mA | 1512 MHz | 1,668 blocks |

One run of each. Idle, the tablet draws 8 mA (about 30 mW) less. Loaded, it does 1.49 times the work and draws 171 mA (about 0.7 W) more; 61 °C is well under the first trip at 75 °C.

Idle, 29 of 30 readings were 480 MHz (at 800 mV), taken with shell builtins only. Reading `scaling_cur_freq` with `cat` shows 1008 MHz: the new process starts at half load in the scheduler (`post_init_entity_util_avg`) and raises the clock itself.

- `axp20x_usb_power` cannot set this PMIC's input limit: it uses the AXP20x table, whose last entry (no limit) matches any value. The limit was set for the test by writing register `0x30` from a small module. The vendor u-boot's values are 0 = 900 mA, 1 = 500 mA, else none.
- There is no `userspace` governor; to fix a frequency, set `scaling_min_freq` and `scaling_max_freq` to it.

## CPU idle and suspend to RAM (2026-12-24)

`patches/suspend/`. Neither CPU idle nor suspend to RAM is in use (`0007` in the same folder, which keeps the PMIC's interrupt on, is): the CPU idle state is off because the tablet has died with it on, and `a50.config` leaves the suspend driver off because the one real suspend tried has not woken.

### CPU idle

The state is off (`status = "disabled"` in the device tree). On 2026-12-24 two boots of Cheip from RAM with it on died without a panic log, after about 5 and 7.5 minutes, with the screen on and four cores online (kernel log streamed to the PC). A third, with the state disabled through sysfs once it was up, was still running at 9.5 minutes. In a later check a boot ran 19 minutes with the state off, had it turned on through sysfs at uptime 1123 s, and reset the same way about 300 s after that (the log ends at 1422 s). The 5 minute death also came at 301 s of uptime, 300 s after the state came into use; the 7.5 minute one does not fit. So the state is the likely cause; what goes wrong inside it, and what would take 300 s, is not known.

One state, `cpu-sleep`, through PSCI `CPU_SUSPEND` with power state `0x10000`, with the latencies from the vendor's device tree. Measured before it was turned off, read from `/sys/devices/system/cpu/cpu*/cpuidle/` after `tablet-revive boot mainline`, at 351 s of uptime with the state disabled for 120 s of it:

| Core | Entries | Refused | Time in the state |
| --- | --- | --- | --- |
| 0 | 0 | 4542 | 0 s |
| 1 | 1398 | 0 | 156 s |
| 2 | 1472 | 0 | 146 s |
| 3 | 2166 | 0 | 82 s |

A call that returns without powering the core down counts as refused, so every entry of cores 1 to 3 powered down and came back through the resume address. Core 0 is refused each time, because the secure monitor only does `WFI` for it. The kernel log shows no lockup or stall.

The monitor takes the hardware spinlock (`0x03004000`) when it powers a core down. The suspend driver was on for this measurement and held that block's clock. With the driver off, `devmem 0x0300172c` on Cheip still read `0x00010001` (clock on, reset released) on 2026-12-24, so the lock is clocked there too.

The state saves nothing measurable ([Power draw](#power-draw-2026-12-25)), so there is no reason to turn it on.

What powers a sleeping core down and up again is not Linux. Read from the two binaries (2026-12-25; disassembly, nothing run):

1. The secure monitor saves the entry address, flushes and turns off the core's data cache, takes the core out of coherency, turns its interrupt controller interface off, takes hardware spinlock `16 + core`, sets bits 17:16 to 01 at `0x07000720 + 0x80 * core` and waits in `WFI` for the power to go.
2. The arisc firmware, which the boot loader starts and which runs this on every boot, takes an interrupt for that request, waits for a per-core state machine at `0x07000780 + 0x80 * (core - 1)`, switches the core off and, on a wake interrupt, on again.
3. Both of its interrupt handlers wait for that state machine in loops with no timeout.

A race there would hang the arisc. No sleeping core would wake then, and the test kernel's crash dump, which also goes through the arisc, would record nothing, so only the watchdog would reset. That fits the silent deaths, but it is not proven. The vendor's 4.9.56 kernel, under Android 10, uses the same `cpu-sleep` state on all four cores with this firmware (its cpuidle counters, 2026-12-25), so the path works there; what mainline does differently is not known. The source of the arisc's firmware ([radxa/allwinner-arisc](https://github.com/radxa/allwinner-arisc)) has this SoC but not this service.

### What suspends the SoC

The secure monitor (OP-TEE) answers PSCI 0.2, which has no `SYSTEM_SUSPEND`. Read from the monitor's binary with Ghidra:

- `CPU_SUSPEND` needs StateID 0, or it returns "invalid parameters".
- On cores 1 to 3 a power-down state arms the core's power-down and waits in `WFI`.
- On core 0, level 0 or 1 is only a `WFI`. Level 2 (`0x02010000`, the vendor tree's `sys-sleep`) sends the arisc coprocessor a message and hands it the SoC. On a wake event its firmware returns through the monitor to the address Linux gave.

The firmware reads what to do from 2 KiB of DRAM at `0x40020000` (the vendor's `super_standby_t`, then `extended_standby_t` at `+0x400`): wake events, a timeout, which power domains stay on and whether the DRAM self-refreshes.

`patches/suspend/` has both halves. A `platform_suspend_ops` driver, `sun8i-a50-standby`, fills the block and calls `CPU_SUSPEND`, and `irq-sun6i-r` lets the firmware see the PMIC's interrupt while suspended. By default the driver keeps every power domain on, the CPU's included.

### The suspend that did not wake

A real suspend ran by mistake. The test script meant to stop before the firmware with `/sys/power/pm_test`, which a kernel without `CONFIG_PM_DEBUG` does not have, and went on to `echo mem >/sys/power/state`. No RTC alarm or timeout was set. The tablet left USB and has not woken. How far the suspend got is unknown.

The SoC watchdog did not reset it because Linux turns it off: the suspend callback of `sunxi_wdt` stops a watchdog that is running, also one the boot stub started. Nothing resets a hang after that point, and `s2idle` goes through the same callback.

What should wake it, read from the sources and not seen to work:

- The power key. `axp20x-pek` keeps the AXP223's key edge interrupts as wake sources, `irq-sun6i-r` unmasks the PMIC's line towards the firmware, and the driver asks for key press and release, as the vendor kernel does (`CPUS_MEM_WAKEUP`).
- Plugging USB in, over the same line (`VBUS_PLUGIN`). Unplugging does not.
- The RTC alarm, which the driver also asks for.

### Before trying again

- Have someone at the tablet.
- Without the driver there is no suspend to RAM: the monitor has no PSCI `SYSTEM_SUSPEND`. `mem` and `freeze` in `/sys/power/state` still suspend to idle, with the watchdog stopped and no wake ever tried, and nothing in the Cheip image writes them: it has no logind daemon (checked in the built image, 2026-12-24). Don't turn `CONFIG_SUSPEND` off to close that: on 32-bit ARM it silently takes kexec, and so `tablet-revive dev`, with it.
- Turn `CONFIG_SUN8I_A50_STANDBY` on in `a50.config`.
- Stop short of the firmware first: `echo core >/sys/power/pm_test`, and read the file back before `echo mem`. `a50.config` now sets `CONFIG_PM_DEBUG`, and `CONFIG_DPM_WATCHDOG`, which panics when a driver hangs for 30 s in suspend or resume and keeps the log.
- `echo N >/sys/module/printk/parameters/console_suspend`, so that ramoops gets the messages of the suspend.
- The second watchdog, `R_WDOG` (`0x07020400`), is unknown to Linux and stays armed. It has not been shown to reset anything.
- The test loop's deadline counts while the tablet sleeps, so a wake after `WATCH_SECONDS` panics at once.

Not tested: any wake, `s2idle`, `pm_test`, `R_WDOG` and the DPM watchdog. The firmware writes progress codes (`0xf3f3xxxx`) to the RTC register `0x0700010c`.

## Power draw (2026-12-25)

The largest saving found is turning the display off, not only its backlight: **88 mA (about 0.37 W) less than what Cheip's screen off saves**. Nothing below changes what the tablet runs.

Display, with the console on the screen (Cheip's shell stopped) and three cores busy at 1512 MHz, two runs of 30 s each:

| State | Battery current | Saves |
| --- | --- | --- |
| Screen on, backlight 50 of 255 | -111, -111 mA | |
| Backlight off (`bl_power`), all that Cheip does | -60, -61 mA | 50 mA |
| Display off (`/sys/class/graphics/fb0/blank`) | +26, +29 mA | 138 mA |

Idle cores, with one core busy and the backlight at 250, everything at 480 MHz (800 mV), 30 s each:

| Cores 1 to 3 | Battery current |
| --- | --- |
| Idle in `WFI` | -156, -161, -158 mA |
| In the `cpu-sleep` state | -156, -160 mA |
| Offline | -147, -145 mA |

So `cpu-sleep` saves nothing measurable, and taking three idle cores offline saves about 12 mA (0.05 W).

How it was measured, on a test kernel from RAM with Cheip from internal storage:

- The battery was full. The USB input was limited to 500 mA (register `0x30`, `power/pmicreg.c`), held at 4.7 V (`voltage_min`), and a new charge cycle started (`charge_behaviour` to `inhibit-charge`, then `auto`). The battery then takes what the system leaves of the USB input and supplies what is missing (positive: charging).
- `power/measure.sh` averages `current_now`. The absolute values depend on the port; the differences do not.
- That kernel's device tree had `cpu-sleep` enabled, turned off through sysfs except while it was measured. It did not hang, in about two minutes with it on in all.
- The load is there so that the battery does not reach what it accepts while charging (about 130 mA at full), which would hide the difference.

Found, not fixed:

- While Cheip's shell holds the display, the kernel ignores `fb0/blank` (how DRM works; not tried). Turning the display off with the screen needs a change in Cheip's shell.
- Cheip's CPU saving does not run here: all four cores stay online with the screen off. `cheip-helper cpu-apply` runs under `set -eu`, and `p=$(cat /var/lib/cheip/perf 2>/dev/null)` ends it when that file is missing, as on this image (traced with `sh -x`). An empty file there should fix it; not tested.
- The vendor's device tree enables a DRAM frequency driver (`allwinner,sunxi-dramfreq`); mainline has none. Not measured.

Not measured: the total draw, Wi-Fi, and Android on the same tablet.

## GPU (2026-12-23)

`patches/gpu/` turns on the Mali-400 MP2 with mainline's `lima`, with no driver change: the A50 compatible in the binding, the GPU node of this board at 600 MHz, and 64 MiB of CMA.

- The vendor's `sys_config.fex` lists 144, 240, 312, 384 and 600 MHz, all at 900 mV, with `dvfs_status = 0`, so its kernel runs the GPU at 600 MHz. Under mainline, `dcdc2` to `dcdc4` read 900 mV.
- The vendor driver sets bit 27 (output enable) of the GPU's PLL. It is already set at reset, so mainline's clock driver needs nothing.
- 200 ms after the last job, `lima` gates the clock.
- The display engine scans out of contiguous memory (CMA), 2.4 MiB per 1024x600 buffer. With `sunxi_defconfig`'s 16 MiB, the fourth new buffer failed and `glmark2` could not draw on the screen (`CREATE_DUMB failed: Out of memory`). With 64 MiB it can.

Checked on the tablet:

- Cold `boot`: `lima` finds the geometry processor, both pixel processors and 64 KiB of L2 cache, with the module clock at 600 MHz. It is `card1` and `renderD128`; the display (`sun4i-drm`) moves to `card2`.
- Cold `boot`: `kmscube`, using the Mesa of the card mounted read-only, renders on `Mali400` at 56 frames/s (the panel's refresh rate), and a screenshot shows the cube.
- `glmark2-es2-drm`, on the screen: score 380 over the `build`, `texture` and `effect2d` scenes, not held to the refresh rate.

```
apk add kmscube glmark2          # on the card system
rc-service cheip-shell stop; sleep 3
(sleep 6 | kmscube -D /dev/dri/card2)          # kmscube quits when stdin is readable
glmark2-es2-drm --winsys-options drm-device=/dev/dri/card2 -b build:duration=3 -b texture:duration=3 -b effect2d:duration=3
```

On the build with everything merged, and no card in the tablet: `kmscube` with Alpine 3.25's Mesa, in a chroot in RAM with `/dev`, `/proc` and `/sys` mounted, rendered on `Mali400` at 56 frames/s with no kernel error.

The `kmscube` cube was also watched on the panel (56 fps, 2026-12-24); the screenshots came from the scanout buffer.

### GPU speed and temperature

The GPU slows down when hot (`patches/thermal/`), after the vendor's stock device tree:

| GPU sensor | 95 °C | 100 °C | 105 °C | 110 °C |
| --- | --- | --- | --- | --- |
| Vendor | 384 MHz | 312 MHz | 240 MHz | off |
| Here | 300 MHz | 300 MHz | 200 MHz | off |

The points are the rates the module divider makes from the 600 MHz PLL (600, 300, 200), so the PLL never has to relock. A change waits at most 100 ms for the running job. When it gives up, `devfreq` logs an error and tries again at its next poll, so long jobs (up to `lima`'s 10 s timeout) would delay a change, each try holding new jobs back; `glmark2`'s are short enough that none was seen. `0008` below waits for an idle GPU on every `lima` board, but only the A50 was seen to hang: upstream it would have to be an A50 quirk. With operating points, `lima`'s default governor (`simple_ondemand`) also lowers the clock when the GPU has little to do, which the vendor does not (`dvfs_status = 0`).

Checked on the tablet from RAM (2026-12-23), drawing with `glmark2-es2-drm` (`build`, `texture`, `effect2d`), with each trip lowered below the sensor's reading to force its step:

| | Clock | Score |
| --- | --- | --- |
| Automatic | 600 MHz in 71 of 74 readings | 377 |
| Held at 600 MHz | 600 MHz | 379 |
| Past the first trip | 300 MHz | 350 |
| Past the second trip | 200 MHz | 291 |

A throttle lifts only while the temperature is falling (the `step_wise` governor). In a minute and a half of `glmark2` the sensor reached 52 °C.

`lima` as it is changes the rate while jobs run, which hangs this GPU: switching between 200, 300 and 600 MHz under `glmark2`, 2820 changes made 12 jobs time out (L2 cache and bus stop timeouts) and the score fell to 9. Stopping the GPU clock around each change was worse, the tablet reset (one try). `patches/thermal/0008` waits for the running jobs and starts none until the rate is set: 3348 changes then made no kernel error, and the score was 343.

### Cheip's shell, with and without the GPU

Cheip uses the GPU by itself when `/dev/dri/renderD128` exists; creating `/var/lib/cheip/gpu-ui-off` forces software rendering. Measured on Cheip OS 0.6.40's home screen, 30 s per case on the same kernel (then with 16 MiB of CMA), with the renderer set by `SLINT_BACKEND` in `/var/lib/cheip/shell.env` and frames counted by `SLINT_DEBUG_PERFORMANCE`. "Swiping" is the notification shade pulled down and up 36 times; "nonstop" is `refresh_full_speed`, which redraws as fast as it can.

| | GPU | Software |
| --- | --- | --- |
| Swiping: frames/s | 19.1 | 3.6 |
| Swiping: shell CPU (100 % is one core) | 31 % | 57 % |
| Nonstop: frames/s | 13.7 | 3.9 |
| Nonstop: shell CPU | 15 % | 95 % |
| Idle: shell CPU | 0.6 % | 0.6 % |
| Idle: shell memory (PSS) | 76 MB | 37 MB |
| Swiping: shell memory (PSS) | 84 MB | 49 MB |
| Swiping: `MemAvailable` | 757 MB | 805 MB |

Leave the GPU on, which the image already does. Swiping goes from 3.6 to 19 frames/s, for about 45 MB less available memory out of 1 GB. Still unexplained: redrawing the whole home screen reaches only about 14 frames/s on the GPU while the CPU is mostly idle.

## Volume keys and accelerometer

`patches/x-inputs/`. The volume keys are not on the LRADC: they are a resistor ladder on channel 0 of the general-purpose ADC (`0x05070000`, SPI 0), 90 mV for Volume + and 260 mV for Volume −, about 1.8 V at rest. The stock kernel reads them with `sunxi-gpadc` (`/proc/interrupts` counted its line and none for the LRADC, and `sys_config.fex` `[gpadc]` has the two voltages). Mainline's D1 driver (`sun20i-gpadc-iio`) has the same registers, and `adc-keys` polls it every 50 ms.

The accelerometer is an SC7A20 on I2C1 at `0x19` (PH2, PH3), which mainline's `st_accel` knows. The stock system polls it, so the node has no interrupt. Its mount matrix maps the chip to the panel's native landscape orientation.

After a cold boot (2026-12-23) both were there: `adc-keys` registered `KEY_VOLUMEUP` and `KEY_VOLUMEDOWN`, the GPADC read 1.79 V with no key down, and the accelerometer read 10.04 m/s² on one axis. Checked by hand on 2026-12-24: both volume keys register. Held flat, upright and on its right edge, the chip read about 1 g on −Z, +Y and +X, which gives the matrix in the tree; the one first derived from vendor code was wrong. With the fix, the driver's `mount_matrix` file reads it back and the tablet lying flat reads z = +936 raw (about +1 g) after it (2026-12-24).

At the driver's default of 1 Hz, one reading of the three axes takes 6 s, because each axis is powered up and waits for two samples; at 100 Hz it takes 0.1 s (measured 2026-12-23). `iio-sensor-proxy` raises the rate by itself. Anything else that reads the sysfs files should write `sampling_frequency` first. At rest, readings scatter by up to 0.13 g at both rates, small next to the 1 g that screen rotation works with.

Cheip's shell does not use `iio-sensor-proxy` here: it reads the sensor's files itself and turns the screen after three matching readings. At 1 Hz that means holding the tablet still for about 20 s, so with auto-rotate on, turning it seemed to do nothing; `cheip/files/a50.start` now sets 100 Hz. Neither 0.6.40 nor 0.6.46 reads a file named `mount_matrix`, so the shell takes the raw axes, which turn the screen the right way here (checked in QEMU). The matrix flips X, and a release that reads it has to mirror its side orientations to match: check rotation again after upgrading Cheip.

Checked on 2026-12-24 in QEMU, with Cheip 0.6.40 and the real `st_accel` driver on a simulated chip (`i2c-stub`) holding the tablet's readings: the screen turned the right way for upright and both sides and stayed put lying flat, after 17 to 22 s at 1 Hz and 1 to 2 s at 100 Hz.

On the tablet at 100 Hz (2026-12-24), the person holding it reported that the screen turns for upright and both sides. Upside down it does not flip: the shell treats that as upright on purpose (`orientation()` in its `ctl_rotate.rs`), though the sensor reports it (y -996, against +1016 upright). A Cheip shell built from its main branch and patched to turn a tablet upside down followed all four ways, and a tap upside down opened the icon touched (2026-12-24, held by hand). The released shell the image installs does not have the patch.

## Bluetooth

The XR829's Bluetooth side is a second interface: UART1 with flow control on PG6 to PG9, its reset on PL2 and its wake line on PL4. It is powered and enabled with the Wi-Fi side. `patches/xr829-bt/` adds the UART, an `rfkill-gpio` for the reset, and holds the wake line high. The chip needs its firmware (`fw_xr829_bt.bin`) before it speaks HCI: `xr829-bt/xr829-bt.c` sends it through the chip's boot ROM and hands the UART to `hci_uart`. The ROM's protocol is taken from Xradio's `hciattach_xradio.c` (GPL-2.0-or-later, in [sonic_pad_os](https://github.com/CrealityTech/sonic_pad_os)). The process has to stay alive: `hci0` goes when it exits.

```
bash devices/multilaser-m9s-go/mainline/xr829-bt/build.sh         # -> $HOME/a50/out/xr829-bt/bt.tar
tablet-revive boot devices/multilaser-m9s-go/mainline
tablet-revive push <path to bt.tar> /bt.tar
tablet-revive shell --file devices/multilaser-m9s-go/mainline/xr829-bt/scan.sh
```

The chip holds no Bluetooth address, so `xr829-bt` makes up a locally administered one at each start; `-a` sets a fixed one.

Blocking the chip's rfkill (`rfkill block bluetooth`, or airplane mode) drives its reset line and so loses the firmware. `xr829-bt` exits once the rfkill is unblocked again, and whatever started it has to start it anew. On the Cheip card that is the `a50-bluetooth` service, which also gives it an address derived from the chip ID.

Tested on the tablet after a cold boot (2026-12-23): the firmware loaded with flow control on, `hci0` came up and heard 9 Bluetooth LE advertisers in 5 s. Blocking and unblocking the rfkill, then starting `xr829-bt` again, scanned again (twice). Started while the rfkill was blocked, it waited, then brought `hci0` up 5 s after the unblock and scanned. Not tested: the service on the card, pairing, audio, and Bluetooth while Wi-Fi is in use.

## Video engine (2026-12-24)

`patches/video/` brings up the video engine with mainline's `cedrus`, which decodes H.264, HEVC, MPEG-2 and VP8 through the V4L2 stateless API. It adds the A50 to `cedrus`, the engine's node, and the two pieces of SRAM it takes from the system controller. `sunxi_defconfig` already builds `cedrus` in, so the config does not change.

- The engine is at `0x01c0e000`, interrupt SPI 25. Its clock is 456 MHz from `pll-ve` (the vendor's device tree asks for 460), the MBUS gate 400 MHz and the bus 200 MHz. All of them, and the PLL, are off when nothing decodes.
- The system controller (`0x03000000`) hands it two SRAM areas: 2 MiB at `0x01a00000` (bit 0 of register 0, as on the H616) and SRAM C at `0x00038000` (bit 24 of register 4, as on the A64). The vendor driver also clears bits 1 to 30 of register 0; decoding did not need that.
- The vendor kernel puts the engine behind the IOMMU. The IOMMU resets to bypass, so the engine works with physical addresses and no IOMMU driver.
- The 64 MiB of CMA set for the [GPU](#gpu-2026-12-23) was enough at 1080p.

Checked on the tablet, booted from RAM, with the Alpine userland in `video/` (GStreamer 1.28.9, FFmpeg 9.1):

- 60-frame clips from libx264, libx265, libvpx and FFmpeg's MPEG-2 encoder. H.264 baseline 640x480, main 720p, high 1080p, 720p with 4 slices and B-frames, interlaced 576p, HEVC main 720p and 1080p, and VP8 720p: every frame identical to software decoding (MD5 of each). MPEG-2 720p: PSNR 71 dB against FFmpeg's decode (MPEG-2 does not require a bit-exact inverse DCT).
- With the driver unbound and both SRAM areas handed back to the CPU, binding it again takes them again and it decodes. With SRAM C alone handed back, H.264 main 720p still decoded identically (2026-12-24), so the driver may not need it. An earlier try with one area handed back reset the tablet (which one was not recorded).

10 s of 1080p30 (H.264 at 8 Mbit/s, HEVC at 6 Mbit/s), one run each, start-up included, so about 28 fps is full speed for a 30 fps playback. CPU is in percent of one of the four cores.

| | Video engine | Software |
| --- | --- | --- |
| H.264, decode only | 79 fps, 34 % | 34 fps, 322 % (`ffmpeg`, 4 threads) |
| HEVC, decode only | 120 fps, 42 % | 17 fps, 257 % (`ffmpeg`, 4 threads) |
| H.264 to the screen, at 30 fps (`playbin`, `kmssink`) | 28 fps, 12 % | 27 fps, 233 % |
| H.264 through `videoconvert ! videoscale` to RGBA 1024 wide, at 30 fps (Cheip's player scales to at most 720, which `play` now does) | **2.4 fps**, 100 % | 18 fps, 258 % |

### Apps

- Cheip's player (GStreamer `playbin`) picks `v4l2slh264dec` by itself and gets much slower, so the Cheip image keeps software decoding ([`cheip/files/shell.env`](cheip/files/shell.env)). Its video sink converts and scales every frame to RGBA on the CPU (`shell/src/media.rs` in cheip-os), and GStreamer's `v4l2codecs` hands over the decoder's own uncached buffer. That reading it uncached is what costs the time is likely, not proven.
- A change to Cheip that imports that buffer into the GPU instead gets all 30 pictures a second to the player ([branch](https://github.com/felipecrs/cheip-os/tree/video-gpu-scaling), measured at `3d5fcce`, now at `16bbc2c`, proposed upstream in the draft [cheip-os#433](https://github.com/cheipstudio-cmyk/cheip-os/pull/433)). Cheip's Files viewer, 2026-12-25, `testsrc2` H.264 High at 30 fps (3.7 and 7.1 Mbit/s), on the Cheip image booted from RAM with the shell built from 0.6.46, one 20 s run each. CPU is the shell's, in percent of one core:

  | Cheip 0.6.46 | 720p: pictures/s, redraws/s, CPU | 1080p: pictures/s, redraws/s, CPU |
  | --- | --- | --- |
  | software decoding | 30, 18.4, 319 % | 21.3, 14.9, 378 % |
  | video engine | 5, 5, 114 % | 3.2, 3.3, 109 % |
  | video engine, with the change | 30, 17, 37 % | 30, 16, 40 % |

  "Redraws" is what Slint reports: with software decoding and with the change the window redraws less often than the pictures arrive, so it may show fewer of them than the player gets (not checked). With the change and a software decoder the numbers match the first row. The middle row is from the 2026-12-24 run of the same `main` shell and kernel. Screenshots of paused playback matched the same frame decoded on a PC apart from sharp edges, where the scaling differs. A GPU draw made to fail on purpose sent only that video to the RGBA path (with the engine, about a sixth of real speed at 720p and a ninth at 1080p) while music kept playing. Not tried: seeking, Novagram's player, tearing on screen while playing, and a draw failure that was not forced.
- The test's `cheip` mode, run once on the tablet (2026-12-24, decoding as fast as it goes): with the engine, GStreamer's own GL elements (`glupload ! glcolorconvert ! glcolorscale`) reach 18.5 fps at 720p and 8.9 at 1080p, against 4.8 and 2.2 with `videoconvert ! videoscale` on the CPU.
- Subtitles and interlaced video with the engine (2026-12-25, `16bbc2c`): `playbin`'s subtitle overlay cannot take the DMABuf, so the change restarts such a file as RGBA (a 720p MKV with SRT: about 6.5 pictures/s, subtitles shown, as with `main`; 12.5 with software decoding, both builds). Interlaced video is not deinterlaced on either build (combing on screen), because `v4l2slh264dec` [sets the interlace mode only after building its caps](https://github.com/GStreamer/gstreamer/blob/1.28.10/subprojects/gst-plugins-bad/sys/v4l2codecs/gstv4l2codech264dec.c#L417-L423), so the pipeline takes it for progressive; software decoding deinterlaces it on both.
- A player that hands the frames to the display, as `kmssink` does, gets the whole gain.
- mpv and FFmpeg cannot use it yet: V4L2 request decoding is still unmerged ([FFmpeg 20847](https://code.ffmpeg.org/FFmpeg/FFmpeg/pulls/20847), [mpv 14690](https://github.com/mpv-player/mpv/pull/14690)).
- Cheip's browser (WebKitGTK) passes the video devices into its sandbox (read in `BubblewrapLauncher.cpp`); decoding there was not tried, and it probably inherits the player's setting.

Not checked: a start from power-off, suspend, 1080p60, and 10-bit streams. `cedrus` has no VP9 or MJPEG, which the chip's datasheet lists.

### Run the test again

```
bash devices/multilaser-m9s-go/mainline/video/build.sh   # in Linux or WSL: $HOME/a50/out/video.tar.gz
tablet-revive boot devices/multilaser-m9s-go/mainline
tablet-revive shell 'mkdir /video && mount -t tmpfs -o size=800m tmpfs /video'
tablet-revive push <path to video.tar.gz> /video/video.tar.gz
tablet-revive shell --timeout 600 'cd /video && gzip -dc video.tar.gz | tar -xf - && rm video.tar.gz && mkdir -p dev sys proc tmp && mount -o bind /dev dev && mount -o bind /sys sys && mount -t proc proc proc && mount -t tmpfs tmpfs tmp'
tablet-revive shell --timeout 900 'chroot /video /bin/sh /decode-test.sh check'   # or speed, play, cheip
```

The table of Cheip's player under [Apps](#apps) is not from this test. To measure Cheip itself, boot it from RAM, copy the shell to measure over `/usr/bin/cheip-shell` (then `chmod 755` it) and, for the video engine rows, add `export GST_PLUGIN_FEATURE_RANK=` to `/var/lib/cheip/shell.env`, which otherwise keeps software decoding. Set `"setup_done": "1"` (or the first-run wizard covers the screen) and `"screen_timeout": "5"` (never) under `"prefs"` in `/home/user/.local/share/cheip/data.json`. Delete `/run/user/*/gpu-ui-*` before each restart of the shell: the third start in a row, each within 2 minutes of the one before, uses the software renderer (`system/cheip-session` in cheip-os). Grab the screen with playback paused (the hook did that): a grab during playback mixes two pictures and shows broken lines. The pictures were counted by a test-only hook in the shell that is not in the branch. The clips: `ffmpeg -f lavfi -i testsrc2=size=1280x720:rate=30:duration=45 -c:v libx264 -profile:v high -pix_fmt yuv420p -b:v 4M t720.mp4` (1080p: `1920x1080` and `8M`). With subtitles (`subs.srt` is any SRT file): `ffmpeg -f lavfi -i testsrc2=size=1280x720:rate=30:duration=45 -i subs.srt -map 0:v -map 1:s -c:v libx264 -profile:v high -pix_fmt yuv420p -b:v 4M -c:s srt subs.mkv`. Interlaced: `size=720x576:rate=50`, plus `-vf tinterlace=mode=interleave_top,fieldorder=tff -flags +ildct+ilme -x264opts tff=1`.

## Camera (2026-12-25)

`patches/camera/`, `camera/`, `cheip/libcamera/`, `cheip/shell/`. The camera, on the screen's side, delivers raw 640×480 10-bit Bayer at 30 fps, and [libcamera](https://libcamera.org/)'s software ISP turns it into 632×480 pictures on the GPU. The A50's own ISP stays unused.

The stock configuration (`sys_config.fex`, and `vind` in the device tree the stock kernel runs with) names two, and calls them rear and front:

| | `sensor1` (stock: rear) | `sensor0` (stock: front) |
| --- | --- | --- |
| Used by stock | yes | no (`sensor0_used = 0`) |
| Sensor | GalaxyCore GC030A, VGA, one MIPI lane | the same name |
| Address on I2C2 | `0x21` (`sys_config.fex` writes `0x42`) | `0x21` |
| Power-down, reset | PE5, PE6 | PE3, PE4 |

Both use the master clock on PE0 (24 MHz), the bus on PE1/PE2 and the same supplies: I/O 1.8 V from `dldo4` (also port E's supply), analog 2.8 V from `eldo2`, core 1.2 V from `eldo3`. The stock kernel's log finds one GC030A.

The tablet has one camera, and its lens is on the screen's side (seen on the tablet, 2026-12-26). So the one stock calls rear faces the user, and the device tree says so ([Which way up](#which-way-up-2026-12-26)).

`sun6i-csi` does not drive the A50's capture block, which Allwinner calls CSIC, so `sun8i-a50-csi` is a new driver: one parser and one DMA channel write raw Bayer straight to memory, and the ISP and scalers stay unused. The MIPI CSI-2 receiver is the A83T's, and on the A50 the vendor driver adds three writes to it.

Checked on the tablet on 2026-12-24, booted from Android with `tablet-revive boot`. That restarts the SoC through the bootloader without cutting power. The three camera rails were at 700 mV, their lowest setting, when the kernel started.

- The sensor answers its chip ID, and the sensor, the receiver and the video node register.
- 30 of 30 frames arrive at 30.08 fps, both with the sensor's test pattern and live.
- The live frames were nearly black: mean 9 to 14 of 1023 at the longest exposure, 0 at exposure 6. No picture was saved or looked at.
- The analog and core rails are off before streaming, on during it and off after. The I/O rail stays on for port E.
- While streaming, the master clock runs at 24 MHz, the CSI module clock at 300 MHz and the MBUS gate at 400 MHz.
- With `sensor1` held in power-down, nothing answers at `sensor0`'s pins (a test tree, started with `kexec`).
- The first try, with the A83T's receiver setup and the old clock source, got no capture interrupt: streaming started and it never fired. The three added writes went in together with the new clock source below, so the two weren't tried apart.

Not tested: unbinding and rebinding the receiver, and capture while the video engine is busy.

The receiver locks its module clock's rate, which locks the parent PLL too, so the device tree takes `csi-top` from `pll-periph0`, whose rate nothing changes, and keeps it off the display's and the video engine's PLLs. The receiver asks for the 300 MHz the stock device tree does (the vendor takes `pll-video1`).

`tablet-revive check` gains three `MAINTAINERS` warnings from these patches and nothing else (2026-12-24).

### Which way up (2026-12-26)

The device tree says `orientation = <0>` (front) and `rotation = <0>`, and nothing flips in the kernel. Cheip mirrors a front camera's preview and saves its photos and videos unmirrored ([`camera.rs`](https://github.com/cheipstudio-cmyk/cheip-os/blob/548d236b2118a703c59fd9cd0c6af5f999d900b7/shell/src/camera.rs) and [`ctl_camera.rs`](https://github.com/cheipstudio-cmyk/cheip-os/blob/548d236b2118a703c59fd9cd0c6af5f999d900b7/shell/src/ctl_camera.rs) of v0.6.40).

The raw frames are upright and not mirrored. The stock register table, which is ours, writes `0x54` to `0x17`, whose two low bits are 00: normal (01 mirrored, 10 flipped). That is section 5.2 of the [GC030A datasheet](https://www.camemaker.com/shop/gc030a-galaxycore-gc030a-03mp-fsi-rolling-30fps-2115/document/192) (Rev 1.03), and [MediaTek's driver](https://github.com/SnowCat6/DOOGEE-kernel-3.18/blob/f42384521913c9a02281ea63d05d4eb46406af27/drivers/misc/mediatek/imgsensor/src/mt6735m/gc030a_mipi_raw/gc030a_mipi_sensor.c#L47-L69) writes the same value for no mirror.

Stock flipped after the sensor. Read from its firmware:

| Where | What it says |
| --- | --- |
| Device tree, `vind`, `sensor@1` | `sensor1_vflip = <1>`, `sensor1_hflip = <0>` |
| `vin_v4l2.ko` | the capture DMA flips top to bottom: `csic_dma_flip_en` sets bit 13 of its register `0x004`, and `vin_set_addr` gives it the address of the last line |
| `gc030a_mipi.ko` | no flip in the sensor: it sets exposure and gain only |
| `camera.venus.so`, `camera.cfg` | no flip control; `camera_facing = 0` (back), `camera_orientation = 90` |
| `libsurfaceflinger.so` | `ro.sf.rotation = 90` turns Android's screen 90 degrees onto the panel |

A frame flipped top to bottom and then turned 180 degrees (90 + 90) is the frame mirrored. So stock, which called this a rear camera, showed it as a mirror does: the same as a front camera's preview.

Checked on the tablet on 2026-12-26, with the kernel booted from RAM, Cheip from internal storage and the sensor's test pattern:

- Cheip logs the camera as `gc030a front rot 0`.
- A screenshot of the camera app shows libcamera's frame mirrored left to right and upright.
- The photo the shutter saves is that frame as it is. On a 16×12 grid of mean colours it differs from libcamera's frame by 3.5 of 255 on average, and from its mirror image by 71.

Confirmed by eye on 2026-12-26, on a lit scene: the preview and a saved photo are the right way up and the right way round. The picture quality was poor.

### Picture quality (2026-12-26)

Three causes, read from stock's tuning tables, its sensor driver and libcamera, and what changed for each:

| Cause | Change |
| --- | --- |
| No colour matrix and no lens shading correction: libcamera fell back to its `uncalibrated.yaml`. Stock brightens the corners about 1.9 to 2.2 times in red and 1.6 to 1.7 in green and blue | `cheip/files/gc030a.yaml`, made from the stock firmware's numbers. `cheip/libcamera/0014`: libcamera fills its 17×17 shading grid for points from edge to edge, but its shaders read it half a step off, which made the corners about 5 % too bright |
| The white balance moved 20 % of the way to its target on each update, one every fourth frame. A photo is the 9th frame of a new pipeline, so it got about a third | `cheip/libcamera/0013`: all the way for the first 10 frames |
| The gain was rounded down to one of the sensor's five analogue stages (1, 1.42, 1.97, 2.78, 3.78×), and nothing applied the rest | The driver's gain control is the whole gain in 1/64, up to 4×. It picks the stage and sets the sensor's digital gain to the rest, as `sensor_s_gain` in stock's `gc030a_mipi.ko` does (disassembled). `cheip/libcamera/0012` reads it as linear |

The gain control changed its meaning, so the kernel and libcamera have to match: with the root on internal storage from before this and a newer `boot`, or the reverse, the gain comes out wrong. Update both together.

TODO: drop `0013` and `0014` once postmarketOS's libcamera applies the white balance at once after a start and reads the shading grid at its nodes. Neither is reported upstream yet. The sensor driver would also need its two gains as separate controls to go upstream: V4L2 means by analogue gain the gain before the A/D conversion.

`cheip/gc030a-tuning.py` makes the tuning file from `/vendor/lib/libisp_ini.so` of the stock firmware, which is not in the repository:

```
python3 cheip/gc030a-tuning.py <stock /vendor>/lib/libisp_ini.so > cheip/files/gc030a.yaml
```

It takes stock's three colour matrices as they are. The shading tables give a gain against the squared distance from the centre (read from `config_lens_center` in stock's `libisp.so`), which it samples on libcamera's 17×17 grid and writes in steps of 1/64: libcamera copies a table's numbers into bytes as they are, so plain gains such as 1.5 would give a black picture. libcamera takes its statistics before it corrects the shading, so the script also scales red and blue by what the correction does to their ratio to green: without that, the white balance would leave a red cast. Stock's tone curve, noise reduction and sharpening are not carried over.

Checked on the tablet on 2026-12-26, booted from RAM with the new libcamera unpacked into the running system, in one dim room. Statistics only; no picture was looked at. The colour, brightness and frames-a-second rows are from one dim room, before `0014` was added.

| | Flashed image before | With the changes |
| --- | --- | --- |
| Red/green, blue/green in the 9th frame (a photo) | 0.92, 0.91 | 1.02, 0.98 |
| The same in the 100th frame | 1.00, 0.99 | 1.02, 0.98 |
| Mean RGB of the 100th frame | 75, 75, 73 | 84, 83, 81 |
| Raw green mean at 500 lines over the gain range | five steps: 19, 27, 38, 54, 74 | smooth from 19 (64) to 78 (256) |
| libcamera's time per frame with the camera app on screen | 83.7 ms | 85.2 ms |
| Frames a second with nothing drawing them (pulled from Python) | 24.7 | 23.9 |

The preview on screen runs at about 12 frames a second, before and after: that is what 85 ms a frame allows. The time is libcamera's own benchmark in `/var/log/cheip-shell.log` (the 31st to 60th frame after the camera opens), and it includes waiting for the GPU, which the shell also draws with. The 24 to 25 is the software ISP alone, with no screen to feed; it only shows what the tuning costs.

- Cheip's camera app opens from the lock screen, streams with the tuning file and shows a neutral preview.
- Where the shader reads the shading grid (`0014`), with the sensor's test pattern and a test table that rises from 0.25 to 1 across the frame: in each of eight strips the applied gain was within 0.006 of the table read at its nodes. The flashed image's libcamera, without `0014`, was within 0.006 of the table read half a step off, which is up to 0.024 wrong.
- On the real scene, before `0014`, the corners in linear light went from 0.81, 0.91, 1.01 times the centre (red, green, blue) to 1.41, 1.31, 1.48. The scene was not even, so **not checked**: whether stock's shading numbers fit this lens. Point the camera at an evenly lit white wall or sheet of paper: the corners should be neither darker nor brighter than the middle, and not tinted.
- **Not checked:** colours against a known target; which matrix and shading table a light gets, since libcamera picks them by its own estimate of the colour temperature (not compared with a light of known temperature); noise in the corners (the shading gain also raises it), incandescent light. Under very warm light, blown highlights may look slightly cyan: the tables' centre gain for red is 0.9 there, and it applies before the clipping.

### In Cheip

Cheip's camera app uses libcamera through GStreamer. What that needed, beyond the drivers:

| Gap | Fix |
| --- | --- |
| The image had no libcamera | `cheip/APKBUILD` depends on `libcamera`, `libcamera-gstreamer` and `libcamera-ipa` |
| libcamera's `simple` pipeline handler only takes drivers on its list | `cheip/libcamera/0011` adds `sun8i-a50-csi`, with the software ISP |
| Without a sensor helper libcamera cannot tell what the gain control's numbers mean | `cheip/libcamera/0012` |
| libcamera could build no configuration: the video node listed no frame sizes | `VIDIOC_ENUM_FRAMESIZES` in `sun8i-a50-csi` |
| libcamera reads the sensor's crop rectangles | `get_selection` in the GC030A driver |
| The software ISP had nowhere to put its frames | `CONFIG_UDMABUF` |
| Cheip 0.6.40 asks for a 1280×960 preview, which a VGA sensor cannot give | `cheip/shell/` rebuilds the shell to ask for 632×480 |

Checked on the tablet on 2026-12-25, with the kernel booted from RAM, Cheip from internal storage, and the libcamera packages installed by hand into the running system. The pictures were the sensor's test pattern.

- `cam -l` lists the camera.
- The software ISP runs on the Mali-400 and streams 632×480 at 30 fps, with a few frames late now and then. Its colour bars and ramps match the raw frame; flat areas are even to within 1 of 255.
- Exposure and gain work: in a dark room libcamera's loop went from the lowest values to 500 lines (32.9 ms) and 3.78×.
- The camera app's GStreamer pipelines (the ones of `shell/src/camera.rs`, run from Python): at 1280×960 they stop with `Internal data stream error`, as the released app does; at 632×480 the preview gets frames and a 5 s recording makes a 632×480 H.264 MP4 of 114 frames.

- With the shell rebuilt by the steps of `cheip/shell/build.sh` (run by hand) and copied over `/usr/bin/cheip-shell`, the camera app shows the test pattern on the screen, turned by the 180° the device tree said then. Its shutter saves a 632×480 JPEG, and its Video mode an H.264 and AAC MP4. One clip recorded from the app had about 13 frames a second, against 24 to 30 without the screen. `camtest`, Cheip's check of its camera code, passes. The binary `cheip/shell/build.sh` itself makes was then run the same way: preview and photo.

The room was dark, and a lit scene was first looked at on 2026-12-26: the picture quality was poor, see [Picture quality](#picture-quality-2026-12-26). Not checked: whether the recording's sound is in step with its picture. For which way up the picture stands, see [Which way up](#which-way-up-2026-12-26).

### Raw capture

To test the drivers alone, build the capture program in WSL or Linux, from this folder, then boot and run it:

```
bash docker.sh arm-linux-gnueabihf-gcc -O2 -Wall -static camera/capture.c -o $HOME/a50/out/capture
tablet-revive boot devices/multilaser-m9s-go/mainline
tablet-revive push <path to capture> /dev/capture
tablet-revive shell --timeout 120 --file devices/multilaser-m9s-go/mainline/camera/test.sh
```

`capture -p` turns on the sensor's test pattern, colour bars, ramps and line charts (the register is from MediaTek's GC030A driver; seen working on 2026-12-25). Without `-p` it prints statistics only. `-o` saves a frame, which shows the room: keep it outside the repository and delete it after looking.

## What is missing for Cheip OS, in order

| # | Block | What exists | Next step |
| - | --- | --- | --- |
| 1 | First boot, text on the screen | works (2026-12-22) | |
| 2 | Root filesystem | postmarketOS with the Cheip shell on the microSD card (2026-12-23), and from [internal storage](#internal-storage), started from `boot` (2026-12-25); Alpine as the fallback | [keep what is changed](cheip/README.md#keeping-settings-across-restarts) across a reboot when it runs from internal storage |
| 3 | USB link to a PC (Cheip's "done when": `ssh user@172.16.42.1`), done on postmarketOS 2026-12-23 | Cheip's gadget: serial and CDC NCM; `ssh` | |
| 4 | Touch: GSL1680 on I2C0 at `0x40`, interrupt PH8, supply `vcc-ctp` 3.3 V | mainline `silead` driver; the firmware file is cut out | the stock `gslX680new.ko` keeps the 7-inch firmware (`ctp_name = gsl1680_7inch`) as the array `GSL1680_7INCH_FW`: 4,818 `{offset, value}` pairs of 32-bit words, the format `silead` loads. `tablet-revive extract-symbol gslX680new.ko GSL1680_7INCH_FW gsl1680-multilaser-m9s-go.fw` wrote it (38,544 bytes, SHA-256 `bb008efc…0d90ba`; kept in the private backup, not in this repository because it is the vendor's data). Works on mainline with finger coordinates checked (see above). |
| 5 | PMIC AXP223 on the R-bank RSB bus | interrupt, power key, battery, USB and AC power supplies, and 750 mA charging (2026-12-23), see [Battery, charging and power key](#battery-charging-and-power-key-2026-12-23) | map the other rails |
| 6 | Display engine, TCON, panel `fx070` (parallel RGB, 48 MHz dot clock) and PWM backlight | works on `sun4i-drm`, with brightness and screen-off (checked by eye, 2026-12-23), see [Display](#display-2026-12-23) | |
| 7 | GPU Mali-400 | mainline `lima`; the Cheip shell renders with it and it slows down when hot (2026-12-23), see [GPU](#gpu-2026-12-23) | |
| 8 | Wi-Fi XR829 on SDIO (`0A9E:2282`, firmware `fw_xr829.bin`, `boot_xr829.bin`, `sdd_xr829.bin` in the stock vendor partition) | `wlan0` scans and joins WPA2 with the vendor driver built out of tree (2026-12-23), see [Wi-Fi](#wi-fi-2026-12-23) | find why the chip misses its start (a retry at boot recovers it) |
| 9 | Sound, volume keys, accelerometer, Bluetooth, video decode | speaker and microphone work, see [Sound](#sound-2026-12-23); [keys and accelerometer](#volume-keys-and-accelerometer) and headphone detection checked by hand; [Bluetooth](#bluetooth) comes up; [video decoding](#video-engine-2026-12-24) works, though Cheip's player stays on software; Cheip's auto-rotate turns the screen (seen by hand, 2026-12-24) | a Cheip release that draws the video engine's frames with the GPU (see [Video engine](#video-engine-2026-12-24)) |
| 10 | Cheip packaging | [`cheip/`](cheip/README.md): device folder and image build (2026-12-23) | to send it to Cheip: a kernel `APKBUILD` that builds from source, and a boot image in the 32 MB `boot` partition |
| 11 | Camera GC030A on MIPI CSI-2 | pictures through libcamera's software ISP, checked with the test pattern (2026-12-25) and by eye (2026-12-26), see [Camera](#camera-2026-12-25) | better picture quality; a Cheip release that previews a VGA sensor |

Newer Android is a separate path; see the device README.

# Mainline Linux on the Multilaser M9S-Go (Allwinner A50)

Goal: run [Cheip OS](https://github.com/cheipstudio-cmyk/cheip-os) (postmarketOS with a Rust shell) on this tablet. Cheip's [porting guide](https://github.com/cheipstudio-cmyk/cheip-os/blob/main/docs/PORTING.md) needs a mainline kernel with DRM/KMS; the stock 4.9.56 kernel has `# CONFIG_DRM is not set`. Mainline has no A50, so this folder adds it.

Status on 2026-12-22: a first-boot kit, built and checked on the PC only. **Nothing has run on the tablet.** The battery was at 0 % while this was written, and every flash needs a yes.

## What is here

| Part | Where | State |
| --- | --- | --- |
| Clock driver `ccu-sun8i-a50` (PLLs, buses, MMC, UART, I2C, SPI, USB, DE/TCON, GPU, VE, audio gates and resets) | `patches/0001`, `0002` | compiles (kernel 7.4.0, gcc 15.2); 70 of the vendor's 109 registers sit at the same offset as the A100's CCU |
| Pin controllers (`PB`..`PH` and the `PL` bank), 93 + 13 pins | `patches/0003` | compiles; tables converted mechanically from the vendor `pinctrl-sun8iw15p1` |
| Device tree: SoC `sun8i-a50.dtsi` and the tablet `sun8i-a50-multilaser-m9s-go.dts` | `patches/0004`, `0006` | compiles without warnings |
| Config fragment `a50.config` on top of `sunxi_defconfig` | `patches/0005` | builds a 6.5 MB `zImage` |
| Test `init`: shows what the kernel found on the screen and in the kernel log, reboots by itself after 10 minutes | `initramfs/init.c` | boots to its pages under QEMU (an emulated Orange Pi PC, so only the image and `init` are proven) |
| `build.sh`: fetches mainline at the base commit, applies the patches, builds `zImage-dtb` | `build.sh` | |
| `tablet-revive pack-boot`: wraps `zImage-dtb` into a boot image made from the stock one | `../../../tools/tablet-revive` | unit-tested |

The patches apply to mainline `c912c0c963de8cfd561de2f7711a06eb3a623f6c` (2026-12-21, reports 7.4.0). Build: `bash build.sh` in Linux or WSL (needs `gcc-arm-linux-gnueabihf libc6-dev-armhf-cross` and the usual kernel build tools; the script lists them).

## How the first boot works

- The stock bootloader loads the `boot` partition and jumps to the kernel at `0x40008000`. `fastboot boot` hangs it (see the device README), so a test means `fastboot flash boot`, with the stock image as the way back.
- The image is the stock boot image with the kernel swapped: a `zImage` with this tablet's device tree appended (`CONFIG_ARM_APPENDED_DTB`), so the bootloader's own device tree is ignored. The stock ramdisk stays in the image and goes unused.
- The kernel talks PSCI to the secure monitor the bootloader leaves at `0x48000000` (the vendor tree has the same `/memreserve/` ranges and the same `psci-0.2` node).
- The screen is the 1024x600 framebuffer the bootloader already set up at `0x46400000` (`simple-framebuffer` in the device tree, shown by `simpledrm` and `fbcon`). The display engine stays untouched, so the kernel must not switch off clocks it doesn't know: the command line has `clk_ignore_unused pd_ignore_unused`.
- The device tree reserves the vendor's ramoops region (`0x48106000`, 384 KiB, same sizes as the stock kernel). The log of a crashed or finished test should be readable from Android afterwards: `su 0 cat /sys/fs/pstore/console-ramoops-0` (the stock kernel has `PSTORE_RAM` and `PSTORE_CONSOLE`). That only works if the bootloader leaves DRAM alone on reset; not checked.
- `init` mounts proc, sys, devtmpfs, debugfs and pstore, then loops over four pages, seven seconds each: kernel and warnings, devices (MMC hosts, network, input, block, DRM, USB device controller), the clock tree as the mainline driver reads it, interrupts. Everything it prints is also written to `/dev/kmsg`. After 600 s it reboots, so a test image can't leave the tablet stuck.
- The page with the clocks is the most useful check of the new clock driver: the bootloader's register values go through it, and the rates can be compared with `devices/.../hardware-dump` `clk-summary.txt` from the running stock kernel.

## Morning test plan

Needs the battery at 50 % or more and your yes for the flash. The tablet has to be out of any other adb session.

1. Image: `a50-test-boot.img` is already built (the scratchpad and `D:\Backups\multilaser-m9s-go\mainline-test\`). To rebuild: `bash build.sh`, then `tablet-revive pack-boot D:\Backups\multilaser-m9s-go\boot-images\boot.img zImage-dtb a50-test-boot.img --cmdline "console=tty0 loglevel=7 clk_ignore_unused pd_ignore_unused"`.
2. Plan only: `tablet-revive flash-boot a50-test-boot.img --rollback D:\Backups\multilaser-m9s-go\boot-images\boot_fencefix.img --dry-run`. It checks the battery and both images and prints what it will do.
3. Flash with `--yes` instead of `--dry-run`. It flashes, waits on the USB id and returns to Android if the test image never shows up.
4. Look at the screen. Good: kernel text within a few seconds, then the four pages. Black screen or the stock boot logo: see below.
5. After ten minutes the tablet reboots by itself. If it boots into the test kernel again, flash the stock image back: `tablet-revive flash-boot boot_fencefix.img --rollback boot.img --yes` (the roles swap), or the manual rows 3 to 6 in [manual-steps.md](../manual-steps.md).
6. In Android, read the pstore log and save it next to the photo of the screen.

If the screen stays black the likeliest causes, in this order: the bootloader doesn't accept a `zImage` where the stock image has a raw kernel; the kernel dies before the framebuffer comes up (no serial to tell); the framebuffer address or format is off (wrong colours, not black). The pstore log shows what ran.

## Checked and not checked

Checked on the PC:

- Register offsets, bit fields, parents, gates and resets of every clock in the driver against the vendor `clk-sun8iw15.[ch]` and `sun8iw15p1-clk.dtsi`; the comparison against the A100 driver found 70 offsets in common.
- Addresses and interrupt numbers of the SoC node against the device tree the bootloader gave the running stock kernel (read on 2026-12-22): GIC, timer (24 MHz, PPI 13, 14, 11, 10), PMU, pinctrl (banks PB, PF, PG, PH on SPI 58 to 61), MMC 0 to 2 (SPI 38 to 40), UART 0 to 4 (SPI 41 to 45), I2C 0 to 2 (SPI 34 to 36), USB (SPI 53 to 57), watchdog, GPU (SPI 62 to 68), DMA, and the reserved ranges.
- The kernel image, the appended-device-tree path and `init` boot under QEMU's `orangepi-pc` (a different SoC with the same Cortex-A7 core).

Not checked, and the places a first boot can disagree:

1. The vendor driver lists `pll_24m` as parent 4 of the CPU and bus clock muxes; the driver here uses `pll-periph0` as the A100 does. It only matters when the CPU clock changes, and cpufreq is not enabled.
2. The framebuffer's pixel order (`a8r8g8b8` assumed). Wrong colours would show it.
3. Which pads carry the debug UART (PB9 and PB10 per `sys_config.fex`, PF2 and PF4 are the other option in the pin table); no serial adapter has been tried, so the log goes to the screen and ramoops only.
4. The microSD slot: the device tree wires card-detect PF6 and card power PF7, but nobody has looked for the slot. The power switch's polarity is a guess.
5. The DMA controller (`sun50i-a100-dma` is the closest match, node disabled) and the USB PHY (A100-like, same addresses).
6. Whether the PLL enable bit is 31 alone (the vendor driver) or also needs an output-enable bit 27 as on the A100.
7. Whether the old kernel's ramoops layout and the mainline one agree, so the log can be read from Android.
8. Everything that is not the clock, pin and device-tree code: the real display engine, backlight, touch, PMIC, Wi-Fi, audio and sensors have no mainline support yet.

## What is missing for Cheip OS, in order

| # | Block | What exists | Next step |
| - | --- | --- | --- |
| 1 | First boot, text on the screen | this kit | the test above |
| 2 | Root filesystem | NAND is behind a closed vendor library; the SD controller is wired | check for a microSD slot (open the case, or probe PF6 and PF7), or use USB; the postmarketOS initramfs mounts the root from there |
| 3 | USB link to a PC (Cheip's "done when": `ssh user@172.16.42.1`) | `usb_otg` and the PHY are in the device tree as a peripheral | check `/sys/class/udc` on the `init` page; then the configfs gadget |
| 4 | Touch: GSL1680 on I2C0 at `0x40`, interrupt PH8, supply `vcc-ctp` 3.3 V | mainline `silead` driver; the firmware file is cut out | the stock `gslX680new.ko` keeps the 7-inch firmware (`ctp_name = gsl1680_7inch`) as the array `GSL1680_7INCH_FW`: 4,818 `{offset, value}` pairs of 32-bit words, the format `silead` loads. `tablet-revive extract-symbol gslX680new.ko GSL1680_7INCH_FW gsl1680-multilaser-m9s-go.fw` wrote it (38,544 bytes, SHA-256 `bb008efc…0d90ba`; kept in the private backup, not in this repository because it is the vendor's data). Not tried: the chip needs its `vcc-ctp` supply, which comes from the PMIC in row 5, so touch waits for that. |
| 5 | PMIC AXP223 on the R-bank RSB bus | mainline `axp20x-rsb` | needs the PRCM clock unit (the A100's `sun50i-a100-r-ccu` has the same offsets) and the RSB node; it also powers the touch and the SD card, and reports the battery |
| 6 | Display engine, TCON, panel `fx070` (parallel RGB, 48 MHz dot clock) and PWM backlight | `simpledrm` on the bootloader framebuffer; Cheip's shell renders in software there | not needed for the first Cheip boot, but there is no screen-off and no brightness without it. The vendor code (`lowlevel_v2x`) describes a DE2-style engine: one display, 4 channels (1 video + 3 UI), scalers, LCD output only. That is the shape of the A64's mixer 0, which mainline's `sun8i-mixer` and `sun4i-tcon` already drive; the live device tree maps blocks at `0x01000000` (engine), `0x06510000` and `0x06511000` (TCON top and TCON LCD0, order not checked), `0x06504000` (DSI) and `0x01400000`. So the work looks like new compatible entries plus the clock and reset wiring, not a new driver. Not verified: nothing was run, and the register blocks were matched by address only. |
| 7 | GPU Mali-400 | `gpu` node in the device tree (disabled), mainline `lima` | enable once the display can scan out its buffers |
| 8 | Wi-Fi XR829 on SDIO (`0A9E:2282`, firmware `fw_xr829.bin`, `boot_xr829.bin`, `sdd_xr829.bin` in the stock vendor partition) | none in mainline | an out-of-tree driver or a port of the vendor one |
| 9 | Sound, sensors (accelerometer `sc7a20` on I2C1 at `0x19`), video decode | none | after the above |
| 10 | Cheip packaging | none | a `devices/multilaser-m9s-go` folder as in Cheip's [`samsung-jflte`](https://github.com/cheipstudio-cmyk/cheip-os/tree/main/devices/samsung-jflte): `device.json`, `APKBUILD`, `kernel/` with these patches and the config. The boot image goes in the 32 MB `boot` partition. |

Newer Android is a separate path; see the device README.

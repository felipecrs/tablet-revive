# Newer Android (12 and up)

The goal is the newest Android this tablet can run, up to Android 17. Today it runs [LineageOS 17.1](../README.md#lineageos-171-gsi) (Android 10) on the stock kernel. No newer Android boots on it yet.

The route, chosen by the owner on 2026-12-23: give the stock kernel 64-bit binder with a module, and put a ready `arm32_binder64` GSI on the internal storage. No image of our own, and nothing on the SD card.

Verified on 2026-12-23:

- The module ([binder64/](binder64/)) gives the stock kernel the 64-bit binder that every Android 12+ GSI found so far needs. It loads on the running tablet and passes its self-check.
- The userspace of Android 12.1 and 13 runs on this kernel next to the installed Android ([how](#running-a-newer-userspace)): toybox, `servicemanager` answering `service list` over 64-bit binder, and a Java program in ART that allocated 312 MB and collected garbage. Android 16's toybox, ART and `servicemanager` start too.
- In the vendor partition, only `vndservicemanager` speaks 32-bit binder. It needs a stand-in ([below](#the-vendor-under-64-bit-binder)).

A first boot still needs that stand-in, VNDK 27 added to the GSI, a first-stage ramdisk and a flash.

## What each version asks of this tablet

| Android | Kernel its network loader wants | Ready 32-bit image (needs 64-bit binder) | VNDK 27 inside | SELinux mapping 27.0 inside | Userspace ran here |
|---|---|---|---|---|---|
| 12.1 | 4.9 | phh v416 `system-squeak-arm32_binder64-ab-vanilla` | no | yes | yes |
| 13 | 4.9 | TrebleDroid ci-20230905 `system-td-arm32_binder64-ab-vanilla` | no | no | yes |
| 14 | 4.14 | TrebleDroid | not checked | not checked | not tried |
| 15 | 4.19 | TrebleDroid | not checked | not checked | not tried |
| 16 | 5.4, 64-bit kernel | TrebleDroid ci-20250617, a pre-release | no | no | all but `service list` |
| 17 | 5.10, 64-bit kernel | none published | - | - | - |

- **Kernel.** The stock kernel is 4.9.56, 32-bit. The limits are checks in Android's own [`NetBpfLoad`](https://android.googlesource.com/platform/packages/modules/Connectivity/+/refs/heads/main/bpf/loader/NetBpfLoad.cpp), not in the kernel, so a patched system can skip them. The Android 16 image above still has the check (its `netbpfload` contains "Android 25Q2 requires 64 bit kernel"). Community patches revert the BPF changes for Android 16 and 17 down to kernel 4.9 ([fuck-bpf](https://github.com/techyminati/fuck-bpf), tested by its author on 4.14 and 4.19 only).
- **VNDK and SELinux.** The vendor partition is from Android 8.1 (API 27). It ships no `libbinder`, `libhwbinder` or `libhidlbase` of its own, so its HAL services use the system's VNDK 27 copies. LineageOS 17.1 has them; none of the images above does. AOSP publishes a [VNDK 27 snapshot](https://android.googlesource.com/platform/prebuilts/vndk/v27) with 32-bit libraries built for a 64-bit platform (42 MB), so they should speak 64-bit binder. Not tried. 12.1's `init` still reads the vendor's `nonplat_sepolicy.cil`.
- **RAM does not rule out any version.** The [CDD](https://source.android.com/docs/compatibility/cdd) lets a 32-bit handheld with an up to HD+ screen have 592 MB or more, declared as a low-RAM device up to 1 GB. How usable 12+ is on 1 GB here is not tested.
- **GPU.** The CDD requires OpenGL ES 2.0 and only recommends 3.1, so Mali-400 is allowed. Whether the 13+ interface runs well on ES 2.0 is not tested.

So 12.1 comes first: of the images checked, only it has the 27.0 SELinux mapping, and its kernel check passes. 13 needs the mapping added, and 16 needs the BPF patches too.

Android 17 has no 32-bit image. [TrebleDroid](https://github.com/TrebleDroid) has `android-17.0` branches with an `arm32_binder64` target, but it has to be built: about 400 GB of disk ([requirements](https://source.android.com/docs/setup/start/requirements)) and the patches above. It waits for a build machine.

## Routes not taken

| Route | Why not |
|---|---|
| 32-bit-binder GSI on the stock kernel | The newest ready image is Android 11 (phh v313), which the owner excluded. |
| Self-built 32-bit-binder Android (up to 14; `libbinder` dropped 32-bit in 15) | The owner doesn't want to build an image. |
| Rebuilt stock kernel | The NAND driver is a closed library and the public tree's copy is empty; the probe build [boot-looped](../README.md#quirks). A wrong NAND driver can damage the flash translation layer. The module avoids all of it. |
| Mainline kernel with Android on the SD card | The way to a newer kernel, but the owner doesn't want the SD card for this: mainline can't drive the NAND. Lima also stops at OpenGL ES 2.0. |

## The vendor under 64-bit binder

The vendor's services link `libbinder` and `libhwbinder` from the system, so they follow whatever protocol the system was built for. A scan of all 243 ELF files in the vendor partition for binder code of their own found one: `/vendor/bin/vndservicemanager` talks to the driver itself and wants protocol 7 (`cmp r2, #7` after `BINDER_VERSION`; its `BINDER_WRITE_READ` uses the 24-byte 32-bit struct). Run on `/dev/vndbinder64`, it logs `kernel driver version (8) differs from user space version (7)` and sleeps.

The fix needs no change to the vendor partition. Android 12.1's own `servicemanager` [takes the device as an argument](https://android.googlesource.com/platform/frameworks/native/+/refs/tags/android-12.1.0_r1/cmds/servicemanager/main.cpp), so the system image can declare `service vndservicemanager /system/bin/servicemanager /dev/vndbinder`. The system's init scripts are parsed first, and the vendor's definition of the same service is ignored. It checks the system's service contexts, so SELinux has to be permissive at first. 12.1's `servicemanager` stays up on the 64-bit `vndbinder`; a boot with the vendor's services talking to it is not tested.

## The binder module

[`bash binder64/build.sh <stock boot.img>`](binder64/build.sh) builds it in Docker (Linux or WSL):

- Android's last 4.9 binder ([`android-4.9-q`](https://android.googlesource.com/kernel/common/+/f9b8314c64640cd10c7b14ce9d2a11a0dc02a941/drivers/android/)) against [pocketbook/kernel-b300](https://github.com/pocketbook/kernel-b300), the closest public tree to the stock kernel.
- The kernel's config and the CRC of each of its 8,546 exported symbols are read out of the stock boot image, so `CONFIG_MODVERSIONS` accepts it. The 13 functions it does not export are looked up by name when the module loads.
- Struct layouts were compared with the debug information in the stock `mali.ko`: the ones binder reads match.

Loaded on a running system it adds `/dev/binder64`, `/dev/hwbinder64` and `/dev/vndbinder64` next to the built-in 32-bit devices. To give it the usual names, the kernel command line renames the built-in driver's devices (`binder.devices=`; this kernel has the parameter) and the module takes them (`devices=`). `binder-test` (run as root) sends a call with a file descriptor and a buffer, gets the reply and runs the memory shrinker. It passed on `binder64` and `hwbinder64`, with nothing in the kernel log. The module can't be unloaded; a reboot removes it.

## Test boot from recovery

[`ramdisk/build.sh <stock boot.img> <out.img>`](ramdisk/build.sh) makes an image for the `recovery` partition: the stock kernel, the command line above, and an [init](ramdisk/init.c) that loads the module under the usual names, runs `binder-test` on all three, writes the results to `m9s-result.txt` on the `cache` partition and reboots. Its only other write is clearing the recovery command in `misc`. If the kernel never reaches that init, the tablet may boot recovery again and again; holding Volume − from off gets fastboot, to flash the stock recovery back.

First run, 2026-12-23: the image logged to the kernel log only, and the result was lost. The tablet booted it and was back in Android by itself about 100 s after `adb reboot recovery`, but `pstore` does not survive a reboot here (a marker written before a plain `adb reboot` was gone too). Not run since the results moved to `cache`.

## Running a newer userspace

[`userspace/`](userspace/) starts a GSI's programs next to the installed Android, without flashing:

```
bash userspace/prepare.sh system-squeak-arm32_binder64-ab-vanilla.img.xz D:/m9s-gsi/a12    # Linux or WSL
bash userspace/run.sh D:/m9s-gsi/a12                                                      # anywhere with adb
```

It mounts the image and its runtime APEXes in a private mount namespace, hands it the 64-bit binder devices, and runs a toybox command, that Android's own `servicemanager` with `service list`, the same `servicemanager` on `vndbinder`, and a Java hello world in its ART. It is not a boot: no init, no HALs, no interface, and the running Android's SELinux policy. Copying the 1.3 GB image to the tablet takes about 11 minutes.

On Android 16, `service list` times out: its `libbinder` waits for the property `servicemanager.ready`, and its `getprop` lists Android 10's properties but can't look one up by name, even with the property set. A boot has its own property service.

Setting it up by hand takes a few things Android's init would do, all in [`device.sh`](userspace/device.sh): `linkerconfig` needs `/apex/apex-info-list.xml`, ART needs `libstatssocket` from the statsd APEX, and the tablet's toybox needs explicit loop devices and copied device nodes.

## Next steps

1. Flash the recovery test image and boot it (`adb reboot recovery`).
2. Add VNDK 27 from the AOSP snapshot, and the `vndservicemanager` stand-in, to a copy of the 12.1 image.
3. Extend the ramdisk's init to mount `system` and `vendor` and hand over to 12.1's `init`, with a deadline that reboots into fastboot.
4. Back up the apps and Wi-Fi settings again, then flash it and wipe data. To go back: the stock recovery, the LineageOS 17.1 image in `system` and its `boot.img`.

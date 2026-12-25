# Newer Android (12 and up)

The goal is the newest Android this tablet can run, up to Android 17. Paused on 2026-12-23: the owner wants the [mainline kernel](../README.md) first, to reuse it for Android later. Today it runs [LineageOS 17.1](../README.md#lineageos-171-gsi) (Android 10) on the stock kernel. Android 12.1 boots on it from the `recovery` slot as a test ([boot test](#boot-test)); it is not installed.

The route, chosen by the owner on 2026-12-23: give the stock kernel 64-bit binder with a module, and put a ready `arm32_binder64` GSI on the internal storage. No image of our own, and nothing on the SD card.

Verified on 2026-12-23:

- The module ([binder64/](binder64/)) gives the stock kernel the 64-bit binder that every Android 12+ GSI found so far needs. It loads on the running tablet and passes its self-check.
- The userspace of Android 12.1 and 13 runs on this kernel next to the installed Android ([how](#running-a-newer-userspace)): toybox, `servicemanager` answering `service list` over 64-bit binder, and a Java program in ART that allocated 312 MB and collected garbage. Android 16's toybox, ART and `servicemanager` start too.
- In the vendor partition, only `vndservicemanager` speaks 32-bit binder. It needs a stand-in ([below](#the-vendor-under-64-bit-binder)).

The [boot test](#boot-test) puts those together.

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
| Mainline kernel with Android on the SD card | Later, after the mainline kernel itself (owner, 2026-12-23). This is the realistic way to 14 and up. It needs Android built from source with its own graphics, Wi-Fi and audio drivers, the GPU brought up (Lima, OpenGL ES 2.0), and the SD card, since mainline can't drive the NAND. |

## The vendor under 64-bit binder

The vendor's services link `libbinder` and `libhwbinder` from the system, so they follow whatever protocol the system was built for. A scan of all 243 ELF files in the vendor partition for binder code of their own found one: `/vendor/bin/vndservicemanager` talks to the driver itself and wants protocol 7 (`cmp r2, #7` after `BINDER_VERSION`; its `BINDER_WRITE_READ` uses the 24-byte 32-bit struct). Run on `/dev/vndbinder64`, it logs `kernel driver version (8) differs from user space version (7)` and sleeps.

The fix needs no change to the vendor partition. Android 12.1's own `servicemanager` [takes the device as an argument](https://android.googlesource.com/platform/frameworks/native/+/refs/tags/android-12.1.0_r1/cmds/servicemanager/main.cpp), so the system image can declare `service vndservicemanager /system/bin/servicemanager /dev/vndbinder`. The system's init scripts are parsed first, and the vendor's definition of the same service is ignored. It checks the system's service contexts, so SELinux has to be permissive at first. 12.1's `servicemanager` stays up on the 64-bit `vndbinder`; a boot with the vendor's services talking to it is not tested.

## The binder module

[`bash binder64/build.sh <stock boot.img>`](binder64/build.sh) builds it in Docker (Linux or WSL):

- Android's last 4.9 binder ([`android-4.9-q`](https://android.googlesource.com/kernel/common/+/f9b8314c64640cd10c7b14ce9d2a11a0dc02a941/drivers/android/)) against [pocketbook/kernel-b300](https://github.com/pocketbook/kernel-b300), the closest public tree to the stock kernel.
- The kernel's config and the CRC of each of its 8,546 exported symbols are read out of the stock boot image, so `CONFIG_MODVERSIONS` accepts it. The 13 functions it does not export are looked up by name when the module loads.
- Struct layouts were compared with the debug information in the stock `mali.ko`: the ones binder reads match.

Loaded on a running system it adds `/dev/binder64`, `/dev/hwbinder64` and `/dev/vndbinder64` next to the built-in 32-bit devices. To give it the usual names, the kernel command line renames the built-in driver's devices (`binder.devices=`; this kernel has the parameter) and the module takes them (`devices=`). `binder-test` (run as root) sends a call with a file descriptor and a buffer, gets the reply and runs the memory shrinker. It passed on `binder64` and `hwbinder64`, with nothing in the kernel log. It now also asks for the caller's SELinux label, which the module delivers (the check passed; a bug in the test's last line then crashed it, fixed and not rerun). The module can't be unloaded; a reboot removes it.

## Test boot from recovery

The test image is for the `recovery` partition: the boot image the tablet runs, with its kernel kept, the command line above and a ramdisk whose [init](ramdisk/init.c) loads the module under the usual names, runs `binder-test` on all three, writes the results to `m9s-result.txt` on the `cache` partition and reboots. Its only other write is clearing the recovery command in `misc`.

```
bash ramdisk/build.sh D:/m9s-gsi/ramdisk                     # Linux or WSL: init, binder64.ko, binder-test
tablet-revive pack-ramdisk boot.img test.img --file init=D:/m9s-gsi/ramdisk/init \
    --file binder64.ko=D:/m9s-gsi/ramdisk/binder64.ko --file binder-test=D:/m9s-gsi/ramdisk/binder-test \
    --append "binder.devices=binder32,hwbinder32,vndbinder32 panic=5 ignore_loglevel printk.devkmsg=on"
tablet-revive try-recovery test.img --stock stock-recovery.img --result /cache/m9s-result.txt --yes
```

`try-recovery` flashes the image to `recovery`, boots it once, prints the result file and flashes the stock recovery back. If the kernel never reaches the init, the tablet may boot recovery again and again; holding Volume − from off gets fastboot, to flash the stock recovery back.

Passed on 2026-12-23: the kernel renamed its own devices (`binder32,hwbinder32,vndbinder32`), the init loaded the module as `binder`, `hwbinder` and `vndbinder`, and `binder-test` passed on all three. The tablet was back in Android by itself about 100 s after `adb reboot recovery`. An earlier run that logged to the kernel log only lost its result: `pstore` does not survive a reboot here.

## Running a newer userspace

[`userspace/`](userspace/) starts a GSI's programs next to the installed Android, without flashing:

```
bash userspace/prepare.sh system-squeak-arm32_binder64-ab-vanilla.img.xz D:/m9s-gsi/a12    # Linux or WSL
tablet-revive userspace D:/m9s-gsi/a12                                                    # anywhere with adb
```

It mounts the image and its runtime APEXes in a private mount namespace, hands it the 64-bit binder devices, and runs a toybox command, that Android's own `servicemanager` with `service list`, the same `servicemanager` on `vndbinder`, and a Java hello world in its ART. It is not a boot: no init, no HALs, no interface, and the running Android's SELinux policy. Copying the 1.3 GB image to the tablet takes about 11 minutes.

On Android 16, `service list` times out: its `libbinder` waits for the property `servicemanager.ready`, and its `getprop` lists Android 10's properties but can't look one up by name, even with the property set. A boot has its own property service.

Setting it up by hand takes a few things Android's init would do, all in [`device.sh`](userspace/device.sh): `linkerconfig` needs `/apex/apex-info-list.xml`, ART needs `libstatssocket` from the statsd APEX, and the tablet's toybox needs explicit loop devices and copied device nodes.

## Boot test

The same [init](ramdisk/init.c), with `m9s.boot_android` on the command line, boots a newer Android from the `recovery` partition. Its system and data are files on the data partition, in `/data/local/tmp/boot-android/`. Nothing is wiped, and `system`, `boot` and the installed Android stay as they are. The init makes every NAND partition but the data partition and `misc` read-only, so the newer Android, running as root, cannot write them.

- [`boot/prepare.sh`](boot/prepare.sh) adds VNDK 27, the [`vndservicemanager` stand-in](boot/m9s.rc), the tablet's [device permissions](boot/ueventd.sun8iw15p1.rc), a few [properties](boot/m9s.prop), Android 10's `healthd` and [stand-ins](boot/camera-compat.c) for libraries the camera can't load, a newer WebView and the [Android 12 form](wifi-overlay/) of the Wi-Fi scan fix to the GSI, and takes Android 12's kernel demands out of its compatibility matrix. Its `<vndk dir>`, `<healthd dir>` and `<webview.apk>` are described at the top of the script.
- [`boot/fstab`](boot/fstab) replaces the vendor's, which names the real data partition, `misc` and the SD card. The newer Android sees none of the three.
- Android wants a factory reset protection partition. The init gives it a blank file as `/dev/block/by-name/frp`, so the real one is left alone.
- The init mounts what first-stage init would and runs the image's own `init` from its `selinux_setup` step, with SELinux permissive.
- A child of the init stays behind. It runs `logcat` inside the newer Android and, once it has booted, [`boot/probe.sh`](boot/probe.sh), which tries the screen, touch, Wi-Fi, audio and camera. 90 s after `boot_completed`, or after 15 minutes (`m9s.deadline=` seconds) or a fourth start of `system_server`, saves the state and a screenshot and reboots.

```
bash userspace/prepare.sh <gsi.img.xz> D:/m9s-gsi/a12                      # Linux or WSL, also the next two
bash boot/prepare.sh D:/m9s-gsi/a12/system.img D:/m9s-gsi/vndk27 D:/m9s-gsi/healthd D:/m9s-gsi/webview.apk D:/m9s-gsi/boot-android
bash ramdisk/build.sh D:/m9s-gsi/ramdisk
tablet-revive pack-ramdisk boot.img test.img --file init=D:/m9s-gsi/ramdisk/init \
    --file binder64.ko=D:/m9s-gsi/ramdisk/binder64.ko --file fstab=boot/fstab --file m9s.prop=boot/m9s.prop --file probe.sh=boot/probe.sh \
    --append "binder.devices=binder32,hwbinder32,vndbinder32 panic=5 ignore_loglevel printk.devkmsg=on androidboot.selinux=permissive androidboot.init_fatal_reboot_target=system m9s.boot_android"
tablet-revive try-recovery test.img --stock stock-recovery.img --files D:/m9s-gsi/boot-android \
    --result /data/local/tmp/boot-android/out/result.txt --pull D:/m9s-gsi/results --wait 1200 --yes
```

`--pull` copies back `result.txt`, `kmsg.txt`, `logcat.txt`, `probe.txt`, `getprop.txt`, `blocks.txt`, `ps.txt`, `meminfo.txt` and `screen.png`.

### Results

Android 12.1 (phh v416), 2026-12-23. The tablet returned to Android 10 by itself each time. The first seven runs could write any NAND partition. Afterwards `bootloader`, `env`, `private`, `frp`, `dto`, `empty`, `media_data` and `metadata` still matched the backup of 2026-12-17 (sha256 of each).

- **First two runs:** init, SELinux, formatting `data.img` and the three service managers worked. The vendor's services and the system's `adbd` and `statsd` then restarted in a loop: `CANNOT LINK EXECUTABLE`. The only `linkerconfig` run, at early-init, had aborted with `SANITIZER_DEFAULT_VENDOR is not defined`, because the 8.1 vendor leaves `ro.vndk.version` unset until post-fs. `boot/prepare.sh` now sets it in `build.prop`.
- **Third run:** everything linked. SurfaceFlinger then found no usable GPU setup, and the graphics allocator could not open `/dev/ion` (`Permission denied`): the device permissions live in the stock boot ramdisk, which this boot does not use. The TEE keymaster crashed, likely for the same reason, and the audio and camera HALs lacked `libeffectsconfig.so` and `libstdc++.so`. All three are now added.
- **Fourth run:** the graphics allocator, composer and keymaster stayed up and zygote finished preloading once. SurfaceFlinger segfaulted in the Mali driver: its shader warm-up asks for a 16-bit float buffer, which Mali-400 refuses. [`boot/m9s.prop`](boot/m9s.prop) turns the warm-up off.
- **Fifth run:** SurfaceFlinger composed a (black) frame and zygote preloaded every time, then aborted before starting `system_server`: `Not allowlisted (3): /dev/kmsg`. The test init had leaked that file into Android.
- **Sixth run:** `system_server` started, the package manager finished its scan, and `BatteryService` then found no `IHealth` service. Android 12 [dropped](https://gitlab.e.foundation/e/os/android_frameworks_base/-/commit/7e5913e73e7c4387eb23c51784b8d7740e7fc615) `healthd`, and the 8.1 vendor has no health HAL. `boot/prepare.sh` now adds Android 10's.
- **Seventh run:** `system_server` got the health service and reached boot phase 500, then died with `invalid checksum`: the test boot had no `/dev/block/by-name/frp`, which first-stage init would have made. The init now makes one over a blank file.
- **Eighth run:** **Android 12.1 booted** (`sys.boot_completed=1`, `system_server` started once), 4 min 44 s after the kernel on a first boot. It has 496 MB of 1006 MB available afterwards. The screen timed out before the screenshot, so nobody has seen it yet. The camera HAL and the Bluetooth HAL keep crashing. Wi-Fi, touch and sound are untested.
- **Ninth run** (`boot/probe.sh`):
  - The screen renders on the Mali-400 (OpenGL ES 2.0), Wi-Fi scans and finds networks, and the battery reads right. The touchscreen and an audio output are registered; nobody has touched or listened yet.
  - A popup on every boot reports an internal problem. The framework wants kernel 4.9.84 and four options the stock 4.9.56 lacks (`CRYPTO_GCM`, `CRYPTO_SHA512`, `IPV6_VTI`, `NETFILTER_XT_MATCH_BPF`). `boot/prepare.sh` now takes those demands out of `compatibility_matrix.3.xml`.
  - No camera: the vendor's `libSmileEyeBlink.so` lists `libandroid_runtime`, `libnativehelper` and `libskia`, which a vendor process can't load on 12. It takes only `__aeabi_llsr` from them, so `boot/prepare.sh` adds stand-ins.
  - SELinux, still permissive, logged 1606 denials.
- **Tenth run**, with both fixes:
  - The popup is gone.
  - Still no camera. The camera HAL now loads and registers its camera, but it speaks the old HAL1 interface, which Android 12 [removed](https://android.googlesource.com/platform/frameworks/av/+/a976df84a463b83f5093ee34e00a726779f34308): `Unsupported HIDL device HAL major version 1`. Patches that put it back on Android 12 were proposed to LineageOS and not merged ([frameworks/av](https://review.lineageos.org/c/LineageOS/android_frameworks_av/+/320525), [frameworks/base](https://review.lineageos.org/c/LineageOS/android_frameworks_base/+/320526)); [crDroid 12.0 shipped them](https://raw.githubusercontent.com/crdroidandroid/android_vendor_crDroidOTA/12.0/changelog_kebab.txt). Using them means building Android ourselves. Not tried. Android 10 here lists the camera.
  - One "app isn't responding" dialog on this first boot (load 8.8, right after copying the 1.5 GB system image to the NAND). The ninth run had none.
- **Eleventh run** (2026-12-25), with WebView 134 and the Wi-Fi overlay in the image:
  - Android booted, and `system_server` started once.
  - WebView 134.0.6998.39 is the current one. A page opened in the test browser started its renderer. Nobody has seen it: a "System UI isn't responding" dialog covered the screenshot on this first boot. `boot/probe.sh` now hides such dialogs.
  - The overlay is in effect: the setting it changes reads `false`. Wi-Fi turned on and found 4 networks. No network is saved, so connecting and staying connected are untested.
  - `netd` logs `Failed to start trafficcontroller` (`Bad address`) and keeps running. Data usage counting is probably broken. Not checked.
- **Twelfth run** (2026-12-25), the first enforcing one (no `androidboot.selinux=permissive`; only the test init's own domain was permissive): Android did not complete its boot. The policy kept `mke2fs` from opening the loop device, so the blank `data.img` was never formatted. The tablet returned to Android 10 by itself.

The test init now adds SELinux rules for that and for the other denials around the blank disks and the `vndservicemanager` stand-in. It compiles (checked with a cross compiler outside Docker), but no boot image was built with it. Other denials remain: the audio HAL creating a TCP socket, `init` mounting on `oemfs` and `vold` reading `vdc`'s process state. The next enforcing boot will show whether they matter.

Not done: installing it in `system` and `boot`. `m9s.boot_system` on the command line makes the same init boot the installed system, and `flash-boot --system` flashes both. Neither has run.

Not booted yet: `m9s.linger=<seconds>`, which keeps the booted Android up for a person to try it. Touch, sound and the power button still need that person.

The test boot needs Android in the `boot` partition. `try-recovery` starts from a rooted Android, and a failed test reboots into whatever `boot` holds.

Behind the installed Android 10 before it could replace it: no camera; SELinux is permissive; data usage counting is in doubt.

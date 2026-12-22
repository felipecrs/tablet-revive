#!/bin/bash
# Build the mainline test kernel for the Multilaser M9S-Go (Allwinner A50) on Linux or WSL.
#
#   build.sh [linux-dir]       default $HOME/a50/linux
#
# Needs: git, make, gcc, bc, flex, bison, libssl-dev, libelf-dev, device-tree-compiler, cpio and
# the 32-bit ARM cross compiler with its C library
#   sudo apt install gcc-arm-linux-gnueabihf libc6-dev-armhf-cross
#
# Result in $OUT (default $HOME/a50/out): zImage-dtb, the kernel with the tablet's device tree
# appended and a test init as built-in initramfs. Pack it into a boot image with
#   tablet-revive pack-boot stock-boot.img zImage-dtb test-boot.img
# or, with the stub that runs a watcher on CPU1 (stub/build.sh) and the whole test cycle
# (test-run.sh: flash the recovery slot, boot it, read the kernel log back from pstore).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
linux=${1:-$HOME/a50/linux}
out=${OUT:-$HOME/a50/out}
# The mainline commit the patches in patches/ apply to (the kernel reported itself as 7.4.0).
base=c912c0c963de8cfd561de2f7711a06eb3a623f6c
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-

if [ ! -d "$linux/.git" ]; then
	git init -q "$linux"
	git -C "$linux" remote add origin https://github.com/torvalds/linux.git
	git -C "$linux" fetch -q --depth 1 origin "$base"
	git -C "$linux" checkout -q FETCH_HEAD
fi
applied() { [ -n "$(git -C "$linux" log -1 --format=%h --grep="$1")" ]; }
if ! applied 'add Allwinner A50 CCU driver'; then
	git -C "$linux" am -q "$here"/patches/*.patch
fi
# patches/test/ is not for mainline: it makes the kernel leave the tablet through the firmware's
# crash dump request, which keeps the RAM, so stub/start.S and test-run.sh can read the log back.
if ! applied 'TEST ONLY: ARM: sunxi: leave the A50'; then
	git -C "$linux" am -q "$here"/patches/test/*.patch
fi

mkdir -p "$out/initramfs"
[ -f "$out/busybox-armhf" ] || bash "$here/initramfs/busybox.sh" "$out/busybox-armhf"
# BOOT_SECONDS: how long the test init runs before it reboots the tablet (default 40); the stub's
# WATCH_SECONDS must be longer. A large value leaves the kernel up for a session on the USB serial port.
"${CROSS_COMPILE}gcc" -O2 -Wall -static -DBOOT_SECONDS="${BOOT_SECONDS:-40}" -o "$out/initramfs/init" "$here/initramfs/init.c"
cat >"$out/initramfs/list" <<EOF
dir /dev 0755 0 0
nod /dev/console 0600 0 0 c 5 1
dir /proc 0755 0 0
dir /sys 0755 0 0
dir /bin 0755 0 0
dir /sbin 0755 0 0
file /bin/busybox $out/busybox-armhf 0755 0 0
file /init $out/initramfs/init 0755 0 0
EOF
# The touchscreen firmware is the vendor's data and stays out of this repository: it comes from the
# private backup (see README) and goes into the image only, never into git.
fw=${TOUCH_FIRMWARE:-/mnt/d/Backups/multilaser-m9s-go/mainline-test/firmware/gsl1680-multilaser-m9s-go.fw}
if [ -f "$fw" ]; then
	cat >>"$out/initramfs/list" <<EOF
dir /lib 0755 0 0
dir /lib/firmware 0755 0 0
dir /lib/firmware/silead 0755 0 0
file /lib/firmware/silead/gsl1680-multilaser-m9s-go.fw $fw 0644 0 0
EOF
fi

cd "$linux"
make -s sunxi_defconfig
scripts/kconfig/merge_config.sh -m -O . .config arch/arm/configs/a50.config >/dev/null
scripts/config --set-str INITRAMFS_SOURCE "$out/initramfs/list"
make -s olddefconfig
make -j"$(nproc)" zImage allwinner/sun8i-a50-multilaser-m9s-go.dtb
cat arch/arm/boot/zImage arch/arm/boot/dts/allwinner/sun8i-a50-multilaser-m9s-go.dtb >"$out/zImage-dtb"
ls -l "$out/zImage-dtb"

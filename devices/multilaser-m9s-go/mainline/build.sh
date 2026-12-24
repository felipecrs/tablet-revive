#!/bin/bash
# Build the mainline test kernel for the Multilaser M9S-Go (Allwinner A50) on Linux or WSL.
#
#   build.sh [linux-dir]       default $HOME/a50/linux
#
# A50=<name> works in $HOME/<name> instead of $HOME/a50, so two agents can build apart.
#
# Run it in the build container, which has the compilers: docker.sh bash build.sh
#
# Result in $OUT (default $HOME/a50/out): zImage-dtb, the kernel with the tablet's device tree
# appended and a test init as built-in initramfs. Pack it into a boot image with
#   tablet-revive pack-boot stock-boot.img zImage-dtb test-boot.img
# or, with the start stub in front (stub/build.sh), with `tablet-revive boot`.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
a50=$HOME/${A50:-a50}
linux=${1:-$a50/linux}
out=${OUT:-$a50/out}
# The mainline commit the patches in patches/ apply to (the kernel reported itself as 7.4.0).
base=c912c0c963de8cfd561de2f7711a06eb3a623f6c
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-

if [ ! -d "$linux/.git" ]; then
	git init -q "$linux"
	git -C "$linux" remote add origin https://github.com/torvalds/linux.git
	git -C "$linux" fetch -q --depth 1 origin "$base"
	git -C "$linux" checkout -q FETCH_HEAD
fi
# patches/ holds the port, then one folder per later driver (patches/display/). patches/test/ is
# not for mainline: it makes the kernel leave the tablet through the firmware's crash dump request,
# which keeps the RAM, so the log can be read back. It goes last.
mapfile -t series < <(find "$here/patches" -name '*.patch' -not -path '*/test/*' | LC_ALL=C sort)
series+=("$here"/patches/test/*.patch)
if [ -z "$(git -C "$linux" log -1 --format=%h --grep='add Allwinner A50 CCU driver')" ]; then
	git -C "$linux" am -q "${series[@]}"
fi
# A patch added or edited here but missing from the tree would be silently left out of the build.
# Not applied by itself: the tree may hold driver work.
have=$(git -C "$linux" log -p --no-merges "$base..HEAD" | git -C "$linux" patch-id --stable | cut -d' ' -f1)
for patch in "${series[@]}"; do
	id=$(git -C "$linux" patch-id --stable <"$patch" | cut -d' ' -f1)
	if ! grep -qx "$id" <<<"$have"; then
		echo "$patch is not in $linux: apply it there, or remove that tree to build it from patches/" >&2
		exit 1
	fi
done

# Files the kernel build reads are replaced only when their content changes: a new timestamp alone
# makes it build and link again.
keep() { cmp -s "$1" "$2" 2>/dev/null && rm "$1" || mv "$1" "$2"; }

# The NAND driver (patches/storage/) is built around the vendor's library, which has no source: it
# is taken from this tablet's own stock boot image, in the private backup (see README), and stays in
# the build tree. Without that image the kernel builds without the driver.
boot=${STOCK_BOOT:-$HOME/tablet-private/multilaser-m9s-go/boot.img}
core=$linux/drivers/block/a50_nand/nc-core.S
if [ -f "$boot" ]; then
	python3 -I "$here/storage/delink.py" "$boot" "$core.new"
	keep "$core.new" "$core"
else
	echo "no stock boot image at $boot (set STOCK_BOOT): this kernel cannot read the NAND" >&2
	rm -f "$core"
fi

mkdir -p "$out/initramfs"
[ -f "$out/busybox-armhf" ] || bash "$here/initramfs/busybox.sh" "$out/busybox-armhf"
[ -f "$out/kexec-armhf" ] || bash "$here/initramfs/kexec.sh" "$out/kexec-armhf"
# BOOT_SECONDS: how long the test init runs before it reboots the tablet (default 40); the stub's
# WATCH_SECONDS must be longer. A large value leaves the kernel up for a session on the USB serial port.
"${CROSS_COMPILE}gcc" -O2 -Wall -static -DBOOT_SECONDS="${BOOT_SECONDS:-40}" -DCARD_ROOT="${CARD_ROOT:-0}" \
	-DNAND_ROOT="${NAND_ROOT:-0}" -o "$out/initramfs/init.new" "$here/initramfs/init.c"
keep "$out/initramfs/init.new" "$out/initramfs/init"
cat >"$out/initramfs/list.new" <<EOF
dir /dev 0755 0 0
nod /dev/console 0600 0 0 c 5 1
dir /proc 0755 0 0
dir /sys 0755 0 0
dir /bin 0755 0 0
dir /sbin 0755 0 0
file /bin/busybox $out/busybox-armhf 0755 0 0
file /sbin/kexec $out/kexec-armhf 0755 0 0
dir /etc 0755 0 0
file /etc/udhcpd.conf $here/initramfs/udhcpd.conf 0644 0 0
file /init $out/initramfs/init 0755 0 0
EOF
# The touchscreen firmware is the vendor's data and stays out of this repository: it comes from the
# private backup (see README) and goes into the image only, never into git.
fw=${TOUCH_FIRMWARE:-$HOME/tablet-private/multilaser-m9s-go/gsl1680-multilaser-m9s-go.fw}
if [ -f "$fw" ]; then
	cat >>"$out/initramfs/list.new" <<EOF
dir /lib 0755 0 0
dir /lib/firmware 0755 0 0
dir /lib/firmware/silead 0755 0 0
file /lib/firmware/silead/gsl1680-multilaser-m9s-go.fw $fw 0644 0 0
EOF
else
	echo "no touch firmware at $fw (set TOUCH_FIRMWARE): this image has no touchscreen" >&2
fi

keep "$out/initramfs/list.new" "$out/initramfs/list"

cd "$linux"
# ccache, when present (the build container has it), so a full rebuild reuses earlier objects.
# mr-boxington cannot: it skips every compile with the -Wp, flag that the kernel passes.
cc=${CROSS_COMPILE}gcc
command -v ccache >/dev/null && cc="ccache $cc"
kmake() { make CC="$cc" "$@"; }
# Configure only when an input changed: it costs more than a small incremental build.
stamp=$out/config.stamp
# what Cheip OS (cheip/) needs on top of the port's own options
extra=$here/cheip/kernel/config-additions
# the stamp's content: whether the NAND library was there
nand=
[ -f "$core" ] && nand=nand
if [ ! -f .config ] || [ ! -f "$stamp" ] || [ "$(cat "$stamp")" != "$nand" ] ||
	[ arch/arm/configs/a50.config -nt "$stamp" ] ||
	[ "$extra" -nt "$stamp" ] ||
	[ arch/arm/configs/sunxi_defconfig -nt "$stamp" ] || [ "$here/build.sh" -nt "$stamp" ]; then
	kmake -s sunxi_defconfig
	scripts/kconfig/merge_config.sh -m -O . .config arch/arm/configs/a50.config "$extra" >/dev/null
	scripts/config --set-str INITRAMFS_SOURCE "$out/initramfs/list"
	kmake -s olddefconfig
	echo "$nand" >"$stamp"
fi
# modules: so a driver being worked on can be built with =m or out of tree, pushed and insmod-ed
kmake -j"$(nproc)" zImage modules allwinner/sun8i-a50-multilaser-m9s-go.dtb
# separately as well, for `tablet-revive kexec`
cp arch/arm/boot/zImage arch/arm/boot/dts/allwinner/sun8i-a50-multilaser-m9s-go.dtb "$out/"
cat arch/arm/boot/zImage arch/arm/boot/dts/allwinner/sun8i-a50-multilaser-m9s-go.dtb >"$out/zImage-dtb"
ls -l "$out/zImage-dtb"

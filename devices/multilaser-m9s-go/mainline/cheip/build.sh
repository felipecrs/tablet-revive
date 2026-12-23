#!/bin/bash
# Build the SD card image with postmarketOS and the Cheip OS shell: cheip/build.sh ->
# $HOME/$A50/out/cheip/disk.img, one ext4 partition that the test initramfs switches to.
# `tablet-revive card MAINLINE_DIR --cheip` runs this and writes the card.
#
# Needs Docker. pmbootstrap runs in a privileged container and keeps its work folder (chroots,
# downloaded packages) in the docker volume <A50>-pmos.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
mainline=$(dirname "$here")
name=${A50:-a50}
work=$HOME/$name
out=$work/out/cheip
cache=$work/cheip-cache
# the vendor's touch firmware, from the private backup: it goes on the card, never into git
fw=${TOUCH_FIRMWARE:-/mnt/d/Backups/multilaser-m9s-go/mainline-test/firmware/gsl1680-multilaser-m9s-go.fw}
[ -f "$fw" ] || { echo "no touch firmware at $fw (set TOUCH_FIRMWARE)" >&2; exit 1; }

# Cheip OS's stable release (its STABLE file): the same packages its phones update to
cheip=0.6.40
url=https://github.com/cheipstudio-cmyk/cheip-os/releases/download/v$cheip
rm -rf "$cache" "$out"
mkdir -p "$cache" "$out/kpkg/root"
fetch() { # file sha256
	curl -fsSL -o "$cache/$1" "$url/$1"
	echo "$2  $cache/$1" | sha256sum -c --quiet
}
fetch cheip-shell-$cheip-r0.apk 32e023f35996153df3b2306ef66fda37c55c5ce887c20e92d8846e9e9f48e9e6
fetch postmarketos-ui-cheip-$cheip-r0.apk 74e3dab0db57abaddee81b0428eae362a675cb929b939227bd81147d2fda4458

# the kernel, the same one `tablet-revive boot` starts, as a package's content
bash "$mainline/docker.sh" bash build.sh
root=$out/kpkg/root
bash "$mainline/docker.sh" bash -c \
	'make -s -C "$HOME/${A50:-a50}/linux" ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- INSTALL_MOD_PATH="$1/usr" INSTALL_MOD_STRIP=1 modules_install' \
	- "$root"
rm -f "$root"/usr/lib/modules/*/build
install -Dm644 "$work/out/zImage" "$root/boot/vmlinuz"
install -Dm644 "$work/out/sun8i-a50-multilaser-m9s-go.dtb" -t "$root/boot/dtbs/allwinner"
install -Dm644 "$work/linux/include/config/kernel.release" -t "$root/usr/share/kernel/multilaser-m9s-go"
install -Dm644 "$fw" "$root/usr/lib/firmware/silead/gsl1680-multilaser-m9s-go.fw"
# devmem, which Alpine's busybox leaves out and tablet-revive needs, from the initramfs' static one
install -Dm755 "$work/out/busybox-armhf" "$root/usr/lib/a50/busybox"
mkdir -p "$root/usr/bin"
ln -s ../lib/a50/busybox "$root/usr/bin/devmem"
tar -C "$out/kpkg" --owner=0 --group=0 -cf "$out/kernel.tar" root
rm -rf "$out/kpkg"

image=a50-pmos:$(sha256sum "$here/Dockerfile" | cut -c1-12)
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" "$here" >/dev/null
docker run --rm --privileged -v /dev:/dev -v "$name-pmos:/work" -v "$here:/cheip:ro" \
	-v "$out:/out" -v "$cache:/cache:ro" "$image" bash /cheip/pmos.sh
ls -l "$out/disk.img"

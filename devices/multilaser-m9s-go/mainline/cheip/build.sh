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
# the vendor's touch and Wi-Fi firmware, from the private backup: they go on the card, never into git
fw=${TOUCH_FIRMWARE:-$HOME/tablet-private/multilaser-m9s-go/gsl1680-multilaser-m9s-go.fw}
[ -f "$fw" ] || { echo "no touch firmware at $fw (set TOUCH_FIRMWARE)" >&2; exit 1; }
wifi_fw=${XR829_FIRMWARE:-$HOME/tablet-private/multilaser-m9s-go/xr829}
[ -f "$wifi_fw/fw_xr829.bin" ] && [ -f "$wifi_fw/fw_xr829_bt.bin" ] || { echo "no XR829 firmware in $wifi_fw (set XR829_FIRMWARE)" >&2; exit 1; }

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
# an option whose dependency is missing is dropped without an error
grep -E '^CONFIG_[A-Z0-9_]+=' "$here/kernel/config-additions" | while read -r option; do
	grep -qxF "$option" "$work/linux/.config" || { echo "the kernel lacks $option" >&2; exit 1; }
done
root=$out/kpkg/root
bash "$mainline/docker.sh" bash -c \
	'make -s -C "$HOME/${A50:-a50}/linux" ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- INSTALL_MOD_PATH="$1/usr" INSTALL_MOD_STRIP=1 modules_install' \
	- "$root"
# the Wi-Fi driver, built out of tree against that kernel, and its firmware
A50=$name bash "$mainline/wifi/build.sh"
bash "$mainline/docker.sh" bash -c \
	'make -s -C "$HOME/${A50:-a50}/linux" M="$HOME/${A50:-a50}/xr829/drivers/net/wireless/xr829" \
		ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- INSTALL_MOD_PATH="$1/usr" INSTALL_MOD_STRIP=1 modules_install &&
	depmod -b "$1/usr" "$(cat "$HOME/${A50:-a50}/linux/include/config/kernel.release")"' \
	- "$root"
install -Dm644 -t "$root/usr/lib/firmware" "$wifi_fw"/{boot,fw,sdd}_xr829.bin "$wifi_fw"/fw_xr829_bt.bin
# the program that loads the Bluetooth firmware (cheip/files/a50-bluetooth)
A50=$name bash "$mainline/xr829-bt/build.sh"
install -Dm755 "$work/out/xr829-bt/root/xr829-bt" "$root/usr/lib/a50/xr829-bt"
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

# the release's shell with the changes it still lacks (shell/): pmos.sh puts it over the package's
A50=$name bash "$here/shell/build.sh" "$out" "$cheip"

image=a50-pmos:$(sha256sum "$here/Dockerfile" | cut -c1-12)
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" "$here" >/dev/null
docker run --rm --privileged -v /dev:/dev -v "$name-pmos:/work" -v "$here:/cheip:ro" \
	-v "$out:/out" -v "$cache:/cache:ro" "$image" bash /cheip/pmos.sh
ls -l "$out/disk.img"

#!/bin/bash
# Build the XR829 Wi-Fi driver for the kernel that ../build.sh built, and pack it for a test on the
# tablet: wifi/build.sh -> $HOME/$A50/out/wifi/wifi.tar (driver, firmware, iw and wpa_supplicant).
#
# Needs Docker and a built kernel (docker.sh bash build.sh). The firmware is the vendor's data and
# comes from the private backup (XR829_FIRMWARE). A50=<name> as for build.sh.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
export A50=${A50:-a50}
a50=$HOME/$A50
linux=$a50/linux
src=$a50/xr829
mod=$src/drivers/net/wireless/xr829
fw=${XR829_FIRMWARE:-$HOME/tablet-private/multilaser-m9s-go/xr829}
out=${OUT:-$a50/out}/wifi
# TaterLi's port of the vendor XR829 driver to mac80211 on Linux 6.18; patches/ applies to this commit.
# TODO: drop this out-of-tree driver once mainline's cw1200 drives the XR829. The XR819 series
# (https://lkml.iu.edu/2612.0/04858.html) comes first and is not merged yet.
base=313eb6339fff278d756b4c62972e550d0bec7bb9

[ -f "$linux/Module.symvers" ] || { echo "build the kernel first: docker.sh bash build.sh" >&2; exit 1; }

if [ ! -d "$src/.git" ]; then
	git init -q "$src"
	git -C "$src" remote add origin https://github.com/nickfox-taterli/yuzuki-chameleon-linux-6.18.29.git
	git -C "$src" sparse-checkout set drivers/net/wireless/xr829
	git -C "$src" fetch -q --depth 1 --filter=blob:none origin "$base"
	git -C "$src" checkout -q FETCH_HEAD
	git -C "$src" -c user.name=build -c user.email=build@localhost am -q "$here"/patches/*.patch
fi
# as in ../build.sh: a patch that is not in the tree would be silently left out of the module
have=$(git -C "$src" log -p "$base..HEAD" | git -C "$src" patch-id --stable | cut -d' ' -f1)
for patch in "$here"/patches/*.patch; do
	id=$(git -C "$src" patch-id --stable <"$patch" | cut -d' ' -f1)
	if ! grep -qx "$id" <<<"$have"; then
		echo "$patch is not in $src: apply it there, or remove that tree to build it from patches/" >&2
		exit 1
	fi
done

# clean first: kbuild keeps an out-of-tree module's objects across a changed kernel config, and they
# then disagree with the kernel about its structs (seen with CONFIG_IPV6; ccache makes it quick)
bash "$here/../docker.sh" bash -c "make -s -C '$linux' M='$mod' ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- clean &&
	make -s -j\$(nproc) -C '$linux' M='$mod' CC='ccache arm-linux-gnueabihf-gcc' \
	ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- CONFIG_XR829_WLAN=m modules"

context=$(mktemp -d)
trap 'rm -rf "$context"' EXIT
mkdir -p "$context/root/lib/firmware"
cp "$here/Dockerfile" "$context/"
cp "$mod/xr829.ko" "$context/root/"
cp "$fw"/{boot,fw,sdd}_xr829.bin "$context/root/lib/firmware/"
DOCKER_BUILDKIT=1 docker build -q --output "type=local,dest=$out" "$context" >/dev/null
ls -l "$out/wifi.tar"

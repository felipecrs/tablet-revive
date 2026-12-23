#!/bin/bash
# Build xr829-bt, which loads the XR829's Bluetooth firmware, and pack it with the firmware for a
# test on the tablet: bluetooth/build.sh -> $HOME/$A50/out/bluetooth/bt.tar
#
# Needs Docker. The firmware is the vendor's data and comes from the private backup
# (XR829_FIRMWARE, as wifi/build.sh). A50=<name> as for build.sh.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
export A50=${A50:-a50}
fw=${XR829_FIRMWARE:-$HOME/tablet-private/multilaser-m9s-go/xr829}
out=${OUT:-$HOME/$A50/out}/bluetooth

mkdir -p "$out/root/lib/firmware"
cp "$fw/fw_xr829_bt.bin" "$out/root/lib/firmware/"
bash "$here/../docker.sh" arm-linux-gnueabihf-gcc -O2 -Wall -Wextra -Werror -static \
	-o "$out/root/xr829-bt" "$here/xr829-bt.c"
tar -C "$out/root" -cf "$out/bt.tar" xr829-bt lib/firmware/fw_xr829_bt.bin
ls -l "$out/bt.tar"

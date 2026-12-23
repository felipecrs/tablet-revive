#!/bin/bash
# Make the test boot image for the recovery partition. On Linux or in WSL, after
# ../binder64/build.sh.
#
#   build.sh <stock boot.img> <out.img>
#
# The image keeps the stock kernel and runs init.c from its ramdisk.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
boot=$(realpath "$1")
out=$(realpath "$2")
work=$HOME/binder64
image=binder64-build:$(sha256sum "$here/../binder64/Dockerfile" | cut -c1-12)

docker run --rm --user "$(id -u):$(id -g)" -v "$here:$here:ro" -v "$work:$work" "$image" \
	arm-linux-gnueabihf-gcc -static -O2 -Wall -Werror -o "$work/init" "$here/init.c"

# binder.devices= renames the built-in driver, panic= reboots a crash, the rest keeps every log line
python3 -I "$here/pack.py" "$boot" "$out" \
	"binder.devices=binder32,hwbinder32,vndbinder32 panic=5 ignore_loglevel printk.devkmsg=on" \
	init="$work/init" binder64.ko="$work/binder64.ko" binder-test="$work/binder-test"

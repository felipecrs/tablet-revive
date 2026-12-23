#!/bin/bash
# Build what goes in the test boot image's ramdisk. On Linux or in WSL, after ../binder64/build.sh.
#
#   build.sh <out dir>
#
# The out dir gets init (from init.c), binder64.ko and binder-test, for
# `tablet-revive pack-ramdisk` (see ../README.md).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"
work=$HOME/binder64
image=binder64-build:$(sha256sum "$here/../binder64/Dockerfile" | cut -c1-12)

docker run --rm --user "$(id -u):$(id -g)" -v "$here:$here:ro" -v "$work:$work" "$image" \
	arm-linux-gnueabihf-gcc -static -O2 -Wall -Werror -o "$work/init" "$here/init.c"
cp "$work"/{init,binder64.ko,binder-test} "$1/"

#!/bin/bash
# Build the SD card image: rootfs/build.sh -> $HOME/$A50/out/card/disk.img
# Needs Docker and the initramfs' busybox (mainline/build.sh makes it).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
out=$HOME/${A50:-a50}/out
context=$(mktemp -d)
trap 'rm -rf "$context"' EXIT
cp -r "$here/Dockerfile" "$here/overlay" "$context/"
cp "$out/busybox-armhf" "$context/"
DOCKER_BUILDKIT=1 docker build -q --output "type=local,dest=$out/card" "$context" >/dev/null
ls -l "$out/card/disk.img"

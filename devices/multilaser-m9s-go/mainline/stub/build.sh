#!/bin/bash
# Build the 1 KiB bring-up stub and prepend it to the kernel image.
#
#   stub/build.sh [zImage-dtb] [out]
#
# WATCH_SECONDS (default 45) is the test loop's deadline: the kernel resets the tablet that long
# after it starts, unless something moves it.
# Defaults: $HOME/a50/out/zImage-dtb, $HOME/a50/out/kernel-stub.bin
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
a50=$HOME/${A50:-a50}
image=${1:-$a50/out/zImage-dtb}
out=${2:-$a50/out/kernel-stub.bin}

tmp=$(mktemp -d)
arm-linux-gnueabihf-gcc -nostdlib -static -Wl,-Ttext=0 -Wl,--build-id=none \
	-DWATCH_SECONDS="${WATCH_SECONDS:-45}" -o "$tmp/start.elf" "$here/start.S"
arm-linux-gnueabihf-objcopy -O binary "$tmp/start.elf" "$tmp/start.bin"
[ "$(stat -c %s "$tmp/start.bin")" -eq 1024 ] || { echo "stub is not 1024 bytes" >&2; exit 1; }
cat "$tmp/start.bin" "$image" >"$out"
rm -r "$tmp"
printf 'wrote %s\n' "$out"

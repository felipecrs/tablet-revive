#!/bin/bash
# Build the 1 KiB bring-up stub, with its arisc watcher, and prepend it to the kernel image.
#
#   stub/build.sh [zImage-dtb] [out]
#
# WATCH_SECONDS (default 45) is when the watcher resets the tablet whatever the kernel does.
# Defaults: $HOME/a50/out/zImage-dtb, $HOME/a50/out/kernel-stub.bin
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
a50=$HOME/${A50:-a50}
image=${1:-$a50/out/zImage-dtb}
out=${2:-$a50/out/kernel-stub.bin}

tmp=$(mktemp -d)
or1k-elf-as -o "$tmp/watch.o" <(arm-linux-gnueabihf-gcc -E -P -x assembler-with-cpp "$here/watch-arisc.S")
or1k-elf-ld -Ttext=0x3000 -o "$tmp/watch.elf" "$tmp/watch.o"
# the arisc runs little-endian, the assembler writes big-endian words
or1k-elf-objcopy -O binary --reverse-bytes=4 "$tmp/watch.elf" "$tmp/watch-arisc.bin"
arm-linux-gnueabihf-gcc -nostdlib -static -Wl,-Ttext=0 -Wl,--build-id=none -Wa,-I,"$tmp" \
	-DWATCH_SECONDS="${WATCH_SECONDS:-45}" -o "$tmp/start.elf" "$here/start.S"
arm-linux-gnueabihf-objcopy -O binary "$tmp/start.elf" "$tmp/start.bin"
[ "$(stat -c %s "$tmp/start.bin")" -eq 1024 ] || { echo "stub is not 1024 bytes" >&2; exit 1; }
cat "$tmp/start.bin" "$image" >"$out"
rm -r "$tmp"
printf 'wrote %s\n' "$out"

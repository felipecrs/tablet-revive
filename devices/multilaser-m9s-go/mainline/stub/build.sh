#!/bin/bash
# Build the 1 KiB bring-up stub and prepend it to the kernel image.
#
#   stub/build.sh [linux-dir] [zImage-dtb] [out]
#
# WATCH_SECONDS (default 45) is when the CPU1 watcher resets the tablet whatever the kernel does.
# Reads the physical address of the printk buffer from System.map (kernel virtual address minus
# PAGE_OFFSET 0xc0000000, plus the RAM base 0x40000000) so the watcher can copy it into the
# ramoops pmsg zone. Defaults: $HOME/a50/linux, $HOME/a50/out/zImage-dtb, $HOME/a50/out/kernel-stub.bin
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
a50=$HOME/${A50:-a50}
linux=${1:-$a50/linux}
image=${2:-$a50/out/zImage-dtb}
out=${3:-$a50/out/kernel-stub.bin}

virt=$(awk '$3 == "__log_buf" { print $1 }' "$linux/System.map")
phys=$((0x$virt - 0xc0000000 + 0x40000000))
tmp=$(mktemp -d)
arm-linux-gnueabihf-gcc -nostdlib -static -Wl,-Ttext=0 -Wl,--build-id=none \
	-DLOG_BUF_PHYS="$(printf '0x%x' "$phys")" -DWATCH_SECONDS="${WATCH_SECONDS:-45}" -o "$tmp/start.elf" "$here/start.S"
arm-linux-gnueabihf-objcopy -O binary "$tmp/start.elf" "$tmp/start.bin"
[ "$(stat -c %s "$tmp/start.bin")" -eq 1024 ] || { echo "stub is not 1024 bytes" >&2; exit 1; }
cat "$tmp/start.bin" "$image" >"$out"
rm -r "$tmp"
printf 'printk buffer at %#x; wrote %s\n' "$phys" "$out"

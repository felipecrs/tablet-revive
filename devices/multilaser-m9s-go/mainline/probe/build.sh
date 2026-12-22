#!/bin/sh
# Builds the probe as a raw binary linked at 0x40008000, the address the bootloader jumps to.
# Needs gcc-arm-linux-gnueabihf. Usage: sh build.sh [output.bin [source.c]] (probe.c by default,
# crashdump.c for the crash-dump-mode test)
set -e
cd "$(dirname "$0")"
out="${1:-probe.bin}"
src="${2:-probe.c}"
elf="$(mktemp)"
arm-linux-gnueabihf-gcc -O2 -Wall -Wextra -marm -mcpu=cortex-a7 -mfloat-abi=soft \
	-ffreestanding -fno-builtin -nostdlib -static -fno-pic -fno-stack-protector \
	-Wl,-T,probe.ld -Wl,--build-id=none -Wl,--no-warn-rwx-segments \
	-o "$elf" start.S "$src"
arm-linux-gnueabihf-objcopy -O binary "$elf" "$out"
rm -f "$elf"
ls -l "$out"

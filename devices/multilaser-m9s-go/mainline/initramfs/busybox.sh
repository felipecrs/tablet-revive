#!/bin/bash
# Build a static ARM busybox for the test initramfs (the shell on the USB serial gadget).
#
#   busybox.sh <output-file>
#
# Downloads the official 1.37.0 source tarball, checks its SHA-256 against the value published
# next to it at busybox.net, and builds with the defconfig minus what fails on current headers:
# `tc` (the kernel headers dropped CBQ) and the x86-only SHA hardware acceleration.
set -euo pipefail

out=${1:?usage: busybox.sh <output-file>}
version=1.37.0
sha256=3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL -o "$work/busybox.tar.bz2" "https://busybox.net/downloads/busybox-$version.tar.bz2"
echo "$sha256  $work/busybox.tar.bz2" | sha256sum -c --quiet
mkdir "$work/src"
tar -xjf "$work/busybox.tar.bz2" -C "$work/src" --strip-components=1
cd "$work/src"
make -s defconfig
sed -i -e 's/^# CONFIG_STATIC is not set/CONFIG_STATIC=y/' -e 's/^CONFIG_PIE=y/# CONFIG_PIE is not set/' \
	-e 's/^CONFIG_TC=y/# CONFIG_TC is not set/' -e 's/^CONFIG_SHA1_HWACCEL=y/# CONFIG_SHA1_HWACCEL is not set/' \
	-e 's/^CONFIG_SHA256_HWACCEL=y/# CONFIG_SHA256_HWACCEL is not set/' .config
# not `yes | make`: yes dies of SIGPIPE when make is done, and pipefail then fails the script
make -s oldconfig >/dev/null 2>&1 < <(yes "")
make -s -j"$(nproc)" busybox >/dev/null
"${CROSS_COMPILE}strip" busybox
cp busybox "$out"

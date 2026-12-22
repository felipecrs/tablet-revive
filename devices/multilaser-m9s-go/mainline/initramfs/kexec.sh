#!/bin/bash
# Build a static ARM kexec for the test initramfs, so a new kernel starts over the network without
# flashing.
#
#   kexec.sh <output-file>
#
# Downloads kexec-tools from kernel.org and checks its SHA-256 against the value in the signed
# sha256sums.asc published next to it.
set -euo pipefail

out=${1:?usage: kexec.sh <output-file>}
version=2.0.32
sha256=8f81422a5fd2362cf6cb001b511e535565ed0f32c2f4451fb5eb68fed6710a5d

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL -o "$work/kexec.tar.xz" "https://www.kernel.org/pub/linux/utils/kernel/kexec/kexec-tools-$version.tar.xz"
echo "$sha256  $work/kexec.tar.xz" | sha256sum -c --quiet
mkdir "$work/src"
tar -xJf "$work/kexec.tar.xz" -C "$work/src" --strip-components=1
cd "$work/src"
./configure --quiet --host=arm-linux-gnueabihf --without-zlib --without-lzma --without-xen LDFLAGS=-static
make -s -j"$(nproc)" >/dev/null
arm-linux-gnueabihf-strip build/sbin/kexec
cp build/sbin/kexec "$out"

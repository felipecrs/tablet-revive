#!/bin/bash
# Build static ARM tinymix, tinyplay and tinycap, to test sound on the test kernel: the test
# initramfs has no audio tools. Push them with `tablet-revive push`.
#
#   docker.sh bash initramfs/tinyalsa.sh $HOME/a50/out
#
# Downloads tinyalsa from GitHub and checks its SHA-256 against the value recorded on 2026-12-23.
set -euo pipefail

out=${1:?usage: tinyalsa.sh <output-dir>}
# TODO: back to a release once tinyalsa tags one with
# https://github.com/tinyalsa/tinyalsa/commit/a36d521c328b16b53360a016aa543491d0aad05e
# In v2.0.0 every write resets the kernel's write position on 32-bit ARM: nothing plays.
commit=0310596b6a50ac413fb8bfaa66385c4f01e8debb
sha256=4defd6ecdd11c2f9e2a62bed3d514a5eeec673d279b6ae11ea13f215c6103e6c

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL -o "$work/tinyalsa.tar.gz" \
	"https://github.com/tinyalsa/tinyalsa/archive/$commit.tar.gz"
echo "$sha256  $work/tinyalsa.tar.gz" | sha256sum -c --quiet
mkdir "$work/src"
tar -xzf "$work/tinyalsa.tar.gz" -C "$work/src" --strip-components=1
cd "$work/src"
# not its Makefile: that one builds position independent executables, which cannot be static
for tool in tinymix tinyplay tinycap; do
	arm-linux-gnueabihf-gcc -O2 -static -s -I include -o "$out/$tool" "utils/$tool.c" src/*.c -ldl
done

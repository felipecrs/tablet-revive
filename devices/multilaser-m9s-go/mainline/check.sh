#!/bin/bash
# The kernel's own review tools on the patch series, the checks upstream reviewers run first:
# checkpatch on every patch (not patches/test/), and the schema check of the tablet's device tree.
#
#   docker.sh bash check.sh [linux-dir]
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
linux=${1:-$HOME/${A50:-a50}/linux}
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
cd "$linux"
status=0
echo "== checkpatch"
mapfile -t series < <(find "$here/patches" -name '*.patch' -not -path '*/test/*' | LC_ALL=C sort)
scripts/checkpatch.pl --strict --terse "${series[@]}" || status=1
echo "== device tree schema check"
# the board's .dtb is rebuilt so that the check runs even when nothing changed
rm -f arch/arm/boot/dts/allwinner/sun8i-a50-multilaser-m9s-go.dtb
make -s CHECK_DTBS=y allwinner/sun8i-a50-multilaser-m9s-go.dtb 2>&1 | tee /tmp/dtbs.log
[ "${PIPESTATUS[0]}" -eq 0 ] && ! grep -q ':' /tmp/dtbs.log || status=1
exit $status

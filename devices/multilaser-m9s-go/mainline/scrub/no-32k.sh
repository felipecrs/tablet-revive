#!/bin/bash
# The known case that `tablet-revive scrub` must find by itself: a device tree whose Wi-Fi power
# sequence no longer asks for the 32 kHz clock, so the kernel leaves the RTC's output as it finds it.
#
#   docker.sh bash scrub/no-32k.sh        -> $HOME/$A50/out/no-32k.dtb, from the built device tree
set -euo pipefail

out=${OUT:-$HOME/${A50:-a50}/out}
cp "$out/sun8i-a50-multilaser-m9s-go.dtb" "$out/no-32k.dtb"
fdtput -d "$out/no-32k.dtb" /pwrseq-wifi clocks clock-names
ls -l "$out/no-32k.dtb"

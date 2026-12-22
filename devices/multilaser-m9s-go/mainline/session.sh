#!/bin/bash
# Boot a test image in the recovery slot and wait for its USB serial shell (see README, "The test loop").
#
#   session.sh <kernel-stub.bin> [tablet-serial]
#
# Build the image for a session with BOOT_SECONDS=100000 build.sh and WATCH_SECONDS=900 stub/build.sh.
# Returns when the tablet's serial gadget (1d6b:0104) answers. End the session with `tablet-revive serial 'reboot -f'`; the stub's watcher resets the tablet anyway after WATCH_SECONDS.
# Needs tablet-revive (set TR if it is not in PATH), adb and root on the Android side.
set -uo pipefail

image=${1:?usage: session.sh <kernel-stub.bin> [tablet-serial]}
serial=${2:-$(adb devices | awk 'NR>1 && $2=="device" && $1 !~ /:/ {print $1; exit}')}
TR=${TR:-tablet-revive}
REC=${REC:-D:/Backups/multilaser-m9s-go/stock-firmware-unpacked/m9s-items/30_RECOVERY_FEX0000_recovery.fex}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

"$TR" pack-boot "$REC" "$image" "$work/recovery.img" --cmdline probe | tail -1
"$TR" flash-boot "$work/recovery.img" --rollback "$REC" --partition recovery --serial "$serial" --yes | tail -1
adb -s "$serial" shell 'su 0 sh -c "rm -f /sys/fs/pstore/*"'
adb -s "$serial" reboot recovery
"$TR" serial --wait 120 'uname -r' >/dev/null
echo "serial shell is up (tablet-revive serial / touch-test)"

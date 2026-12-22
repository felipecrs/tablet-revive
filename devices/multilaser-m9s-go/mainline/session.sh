#!/bin/bash
# Boot a test image in the recovery slot and wait for its USB serial shell (see README, "The test loop").
#
#   session.sh <kernel-stub.bin> [tablet-serial]
#
# Build the image for a session with BOOT_SECONDS=100000 build.sh and WATCH_SECONDS=900 stub/build.sh.
# Prints the serial port when the tablet's gadget (1d6b:0104) shows up. End the session from the shell
# with `reboot -f`; the stub's watcher resets the tablet anyway after WATCH_SECONDS.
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
t0=$(date +%s)
while [ $(( $(date +%s) - t0 )) -lt 120 ]; do
	if command -v powershell.exe >/dev/null; then
		port=$(powershell.exe -NoProfile -Command "Get-PnpDevice -PresentOnly | Where-Object { \$_.InstanceId -like 'USB\\VID_1D6B&PID_0104*' } | ForEach-Object { if (\$_.FriendlyName -match '\\((COM\\d+)\\)') { \$Matches[1] } }" 2>/dev/null | tr -d '\r')
	else
		port=$(ls /dev/serial/by-id/*M9S-Go* 2>/dev/null | head -1)
	fi
	if [ -n "$port" ]; then
		echo "serial port $port after $(( $(date +%s) - t0 )) s"
		exit 0
	fi
	sleep 2
done
echo "the tablet's serial gadget did not appear within 120 s" >&2
exit 1

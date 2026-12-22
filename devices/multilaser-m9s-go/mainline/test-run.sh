#!/bin/bash
# One test cycle of a kernel image with the bring-up stub (see stub/start.S), from Git Bash or WSL
# on the PC the tablet is plugged into:
#
#   test-run.sh <kernel-stub.bin> [tablet-serial]
#
# Packs it into a recovery image, flashes the recovery slot, reboots into it, waits for Android to
# come back (the stub's CPU1 watcher resets the tablet through the firmware's crash dump request
# after WATCH_SECONDS, keeping the RAM), and prints what survived: the ramoops console (the
# kernel's own log once its ramoops driver is up, or the stub's breadcrumb) and the pmsg zone (the
# kernel's printk buffer as the watcher copied it).
#
# Needs tablet-revive (tools/tablet-revive, cargo build --release), adb, the stock recovery image
# in $REC, and root on the tablet (su). Set TR to the tablet-revive binary if it is not in PATH.
set -uo pipefail

image=${1:?usage: test-run.sh <kernel-stub.bin> [tablet-serial]}
serial=${2:-$(adb devices | awk 'NR>1 && $2=="device" && $1 !~ /:/ {print $1; exit}')}
TR=${TR:-tablet-revive}
REC=${REC:-D:/Backups/multilaser-m9s-go/stock-firmware-unpacked/m9s-items/30_RECOVERY_FEX0000_recovery.fex}
work=$(mktemp -d)

"$TR" pack-boot "$REC" "$image" "$work/recovery.img" --cmdline probe | tail -1
"$TR" flash-boot "$work/recovery.img" --rollback "$REC" --partition recovery --serial "$serial" --yes | tail -2
adb -s "$serial" shell 'su 0 sh -c "rm -f /sys/fs/pstore/*"'
adb -s "$serial" reboot recovery
t0=$(date +%s)
sleep 25
until [ "$(adb -s "$serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && [ $(( $(date +%s) - t0 )) -gt 40 ]; do
	[ $(( $(date +%s) - t0 )) -gt 400 ] && { echo "Android did not come back in 400 s: the tablet needs a power cycle" >&2; exit 1; }
	sleep 3
done
echo "Android back after $(( $(date +%s) - t0 )) s"
for f in console-ramoops-0 pmsg-ramoops-0; do
	adb -s "$serial" shell "su 0 sh -c 'cat /sys/fs/pstore/$f'" >"$work/$f.bin" 2>/dev/null
done
echo "--- console-ramoops-0 ($(wc -c <"$work/console-ramoops-0.bin") bytes)"
tr -d '\r' <"$work/console-ramoops-0.bin" | head -c 3000
echo "--- pmsg-ramoops-0 ($(wc -c <"$work/pmsg-ramoops-0.bin") bytes): printable runs"
python3 -I -c '
import re, sys
d = open(sys.argv[1], "rb").read()
for m in re.finditer(rb"[\x20-\x7e\t]{6,}", d):
    print(m.group().decode())' "$work/pmsg-ramoops-0.bin"
cp "$work/pmsg-ramoops-0.bin" "${LOGDIR:-.}/last-pmsg.bin" 2>/dev/null || true
rm -r "$work"

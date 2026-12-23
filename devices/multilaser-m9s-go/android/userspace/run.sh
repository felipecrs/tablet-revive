#!/bin/bash
# Run a newer Android's userspace on the tablet, next to the Android that is installed.
#
#   run.sh <dir from prepare.sh> [adb serial]
#
# Nothing is flashed or installed: the files go to /data/local/tmp, the mounts live in a namespace
# of their own, and the binder module is gone after a reboot. Needs root on the tablet (su 0).
# The files are deleted after a run that passed. After a failed one they stay, so the next run
# does not copy 1.5 GB again.
set -euo pipefail

dir=$1
serial=${2:-$(adb devices | awk '$2 == "device" && $1 !~ /:/ { print $1 }')}
export MSYS_NO_PATHCONV=1 # Git Bash must leave device paths alone
tmp=/data/local/tmp/userspace-$(basename "$dir")

push() { # <file> <device dir>, skipped if a file of that size is already there
	[ "$(adb -s "$serial" shell "stat -c %s $2/${1##*/} 2>/dev/null" | tr -d '\r')" = "$(stat -c %s "$1")" ] ||
		adb -s "$serial" push "$1" "$2/" >/dev/null
}

adb -s "$serial" shell "mkdir -p $tmp/apex"
echo "copying to the tablet (its NAND is slow: the first time takes about 11 minutes)"
push "$dir/system.img" "$tmp"
for f in "$dir"/apex/*.img; do
	push "$f" "$tmp/apex"
done
for f in hello.dex device.sh inside.sh binder64.ko; do
	adb -s "$serial" push "$dir/$f" "$tmp/" >/dev/null
done
adb -s "$serial" shell "su 0 sh -c '[ -e /dev/binder64 ] || insmod $tmp/binder64.ko; sh $tmp/device.sh $tmp'"
# never delete through a mount that leaked out of the namespace
adb -s "$serial" shell "grep -q $tmp /proc/mounts && exit 1; su 0 rm -rf $tmp"

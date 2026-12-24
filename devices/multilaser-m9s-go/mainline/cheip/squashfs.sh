#!/bin/bash
# The card image's root as one compressed file, for internal storage (../README.md "Internal
# storage"): cheip/squashfs.sh [disk.img] -> $HOME/$A50/out/cheip/root.squashfs
# The boot script (files/a50.start) is the one here, not the one the image was built with.
#
# Needs Docker: mounting the image takes a privileged container.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$HOME/${A50:-a50}
img=${1:-$work/out/cheip/disk.img}
out=$work/out/cheip
[ -f "$img" ] || { echo "no card image at $img: run cheip/build.sh first" >&2; exit 1; }
mkdir -p "$out"

docker run --rm --privileged -v /dev:/dev -v "$img:/disk.img:ro" -v "$out:/out" \
	-v "$here/files:/files:ro" debian:trixie-slim bash -c '
	set -euo pipefail
	apt-get update -qq
	apt-get install -qqy --no-install-recommends fdisk squashfs-tools >/dev/null
	# the image holds one ext4 partition
	start=$(sfdisk -d /disk.img | sed -n "s/.*start= *\([0-9]*\),.*/\1/p" | head -1)
	mkdir /root.ro /layer /merged
	mount -o ro,loop,noload,offset=$((start * 512)) /disk.img /root.ro
	mount -t tmpfs tmpfs /layer
	mkdir /layer/upper /layer/work
	mount -t overlay -o lowerdir=/root.ro,upperdir=/layer/upper,workdir=/layer/work overlay /merged
	install -m755 /files/a50.start /merged/etc/local.d/a50.start
	mksquashfs /merged /out/root.squashfs -noappend -comp zstd -quiet -no-progress
	umount /merged /layer /root.ro
	chown '"$(id -u):$(id -g)"' /out/root.squashfs'
ls -l "$out/root.squashfs"

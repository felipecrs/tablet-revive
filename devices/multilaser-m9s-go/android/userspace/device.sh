#!/system/bin/sh
# On the tablet, as root: mount the newer Android in a private mount namespace, hand it the
# 64-bit binder devices as its binder devices, and run inside.sh in it.
#
#   device.sh <dir with system.img, apex/*.img, hello.dex and inside.sh>
set -e
dir=$1
root=$dir/root

if [ -z "$IN_NAMESPACE" ]; then
	mkdir -p "$root"
	: >"$dir/loops"
	status=0
	IN_NAMESPACE=1 unshare -m sh "$0" "$dir" || status=$?
	# loop devices outlive the namespace
	while read -r loop; do losetup -d "$loop" || echo "could not detach $loop"; done <"$dir/loops"
	exit $status
fi

mount -o rprivate none / # toybox looks up a single argument in fstab
if grep -q ' shared:' /proc/self/mountinfo; then
	echo "the mounts are still shared with the running system, not going on"
	exit 1
fi
# toybox losetup refuses a path of 64 bytes or more, so use a short name for the directory
mkdir -p /mnt/newer
mount -o bind "$dir" /mnt/newer
dir=/mnt/newer
root=$dir/root

# toybox 0.8.0's "mount -o loop" fails here with "Block device required", so attach by hand
attach() { # <image> <mount point>
	for n in /sys/block/loop*; do
		[ -e "$n/loop" ] && continue # in use
		loop=/dev/block/${n##*/}
		echo "$loop" >>"$dir/loops" # first: losetup can fail after attaching
		losetup -r "$loop" "$1"
		mount -t ext4 -o ro "$loop" "$2"
		return
	done
	echo "no free loop device"
	return 1
}

attach "$dir/system.img" "$root"
mount -t tmpfs tmpfs "$root/apex"
for img in "$dir"/apex/*.img; do
	apex=${img##*/}
	apex=$root/apex/${apex%.img}
	mkdir "$apex"
	attach "$img" "$apex"
done
# the list apexd would write, linkerconfig reads it
{
	echo '<?xml version="1.0" encoding="utf-8"?><apex-info-list>'
	for d in "$root"/apex/*/; do
		n=$(basename "$d")
		echo "<apex-info moduleName=\"$n\" modulePath=\"/system/apex/$n.apex\" preinstalledModulePath=\"/system/apex/$n.apex\" versionCode=\"1\" versionName=\"\" isFactory=\"true\" isActive=\"true\"/>"
	done
	echo '</apex-info-list>'
} >"$root/apex/apex-info-list.xml"
# a /dev of its own: copies of the few nodes it needs, with the 64-bit binder under the usual names
# (toybox can't bind a device node over another one)
mount -t tmpfs -o mode=755 tmpfs "$root/dev"
cp -a /dev/null /dev/zero /dev/full /dev/random /dev/urandom /dev/ashmem "$root/dev/"
for b in binder hwbinder vndbinder; do
	cp -a "/dev/${b}64" "$root/dev/$b"
done
mkdir "$root/dev/__properties__" "$root/dev/socket"
mount -o rbind /dev/__properties__ "$root/dev/__properties__"
mount -o rbind /dev/socket "$root/dev/socket"
mount -o rbind /sys "$root/sys"
mount -t selinuxfs selinuxfs "$root/sys/fs/selinux" # toybox's rbind left it out
mount -t proc proc "$root/proc"
mount -t tmpfs tmpfs "$root/data"
mkdir -p "$root/data/dalvik-cache" "$root/data/local/tmp"
mount -t tmpfs tmpfs "$root/linkerconfig"
cp "$dir/hello.dex" "$dir/inside.sh" "$root/data/local/tmp/"
chroot "$root" /system/bin/sh /data/local/tmp/inside.sh

#!/bin/bash
# Runs inside build.sh's container: pmbootstrap makes the postmarketOS image with the device
# packages of this folder and Cheip's released ones. /cheip is this folder, /cache the Cheip
# packages, /out gets kernel.tar in and disk.img out, /work persists between runs.
set -euo pipefail

pmbootstrap_tag=3.13.0
pmaports_rev=f4fe4e6ddd764538766b83458b2c5ceffff698c1 # main, 2026-12-22
work=/work/pmbootstrap
aports=$work/cache_git/pmaports

sudo chown builder /work
src=/work/src/pmbootstrap-$pmbootstrap_tag
[ -d "$src" ] || git clone -q --depth 1 -b $pmbootstrap_tag https://gitlab.nura.eco/nura/pmbootstrap.git "$src"
pmb() { "$src/pmbootstrap.py" -c /work/pmbootstrap_v3.cfg -w "$work" "$@"; }
# TODO: drop the patch once pmbootstrap reads a field that Alpine's index splits over two lines.
# No issue yet: the draft is in README.md.
git -C "$src" checkout -qf .
git -C "$src" apply /cheip/pmbootstrap-split-fields.patch

# pmaports, only the pinned commit (pmbootstrap's own clone takes the whole history)
[ -d "$aports/.git" ] || {
	git init -q "$aports"
	git -C "$aports" remote add origin https://gitlab.nura.eco/nura/pmaports.git
}
git -C "$aports" fetch -q --depth 1 origin $pmaports_rev
git -C "$aports" checkout -qf $pmaports_rev
git -C "$aports" clean -qfdx
git -C "$aports" update-ref refs/remotes/origin/main $pmaports_rev

# the first run sets the work folder up: every answer is the default. The paths are written
# down first, or pmaports would be looked for in the container's home, which is thrown away
if [ ! -f /work/pmbootstrap_v3.cfg ]; then
	printf '[pmbootstrap]\nwork = %s\naports = %s\n' "$work" "$aports" >/work/pmbootstrap_v3.cfg
	pmb init >/dev/null < <(yes '') # not a pipe: pipefail would take yes' SIGPIPE as a failure
fi
trap 'pmb shutdown >/dev/null 2>&1 || true' EXIT
trap 'echo "--- the end of pmbootstrap'"'"'s log:"; tail -n 60 "$work/log.txt"' ERR

# the device's packages: pmaports' device and kernel, and Cheip's device package
dev=$aports/device/testing
mkdir -p "$dev/device-multilaser-m9s-go" "$dev/linux-multilaser-m9s-go" \
	"$aports/cheip/cheip-device-multilaser-m9s-go"
cp /cheip/device-multilaser-m9s-go/* "$dev/device-multilaser-m9s-go/"
cp /cheip/kernel/APKBUILD /out/kernel.tar "$dev/linux-multilaser-m9s-go/"
cp /cheip/APKBUILD /cheip/*.post-install /cheip/files/* "$aports/cheip/cheip-device-multilaser-m9s-go/"
# the camera: postmarketOS's libcamera fork, with the A50's capture driver, the GC030A and two fixes
# added (libcamera/). pkgrel=100 puts this build above the fork's own binary.
# TODO: drop once libcamera has all of them. Not sent yet: the patches are the draft.
for p in /cheip/libcamera/*.patch; do
	cp "$p" "$aports/temp/libcamera/"
	sed -i "s/^\tqcam\.desktop$/\t${p##*/}\n&/" "$aports/temp/libcamera/APKBUILD"
done
sed -i 's/^pkgrel=.*/pkgrel=100/' "$aports/temp/libcamera/APKBUILD"

pmb config device multilaser-m9s-go
pmb config ui none
pmb config service_manager openrc # Cheip's services are OpenRC ones
pmb config user user
pmb config hostname m9s-go

# Cheip's released packages go into the local repository, which pmbootstrap indexes and signs
pkgs=$work/packages/edge/armv7
sudo mkdir -p "$pkgs" "$work/config_apk_keys"
sudo rm -f "$pkgs"/cheip-shell-*.apk "$pkgs"/postmarketos-ui-cheip-*.apk
sudo cp /cache/*.apk "$pkgs/"
sudo chown -R 12345 "$work/packages" # pmos, the chroots' user, signs the index there
tar -xzOf /cache/postmarketos-ui-cheip-*.apk etc/apk/keys/cheip-os.rsa.pub 2>/dev/null |
	sudo tee "$work/config_apk_keys/cheip-os.rsa.pub" >/dev/null
pmb chroot -- true # mounts the chroot's /dev, which `index` alone does not on a later run
pmb index

# `checksum` writes down the sum of whatever it downloaded: libcamera's source must stay the one
# pmaports pins
libcamera=$aports/temp/libcamera/APKBUILD
pinned=$(grep '  libcamera-v.*\.tar\.gz$' "$libcamera")
for p in libcamera linux-multilaser-m9s-go device-multilaser-m9s-go cheip-device-multilaser-m9s-go; do
	pmb checksum $p
done
grep -qxF "$pinned" "$libcamera" || { echo "libcamera's source is not the one pmaports pins" >&2; exit 1; }
# --force for libcamera too: a changed patch keeps the version, which pmbootstrap takes as built
pmb build --force --arch armv7 libcamera linux-multilaser-m9s-go device-multilaser-m9s-go cheip-device-multilaser-m9s-go

# pmbootstrap wants a password; a random one that build throws away again below.
# TODO: drop xclip once Alpine's wl-clipboard-x11 stops listing `cmd:xclip` in provides=, which
# clashes with the automatic cmd:xclip=<version> and makes apk refuse it (pulled in by waydroid's
# py3-pyclip). No issue yet: the draft is in README.md.
pmb -y install --zap --single-partition --no-sshd \
	--password "$(openssl rand -hex 16)" \
	--add postmarketos-ui-cheip,cheip-device-multilaser-m9s-go,xclip
pmb shutdown

# with --single-partition the image is the ext4 filesystem itself, with no partition table
rootfs=$work/chroot_native/home/pmos/rootfs/multilaser-m9s-go.img
sudo mount -o loop "$rootfs" /mnt
# `user` without a password: ssh over the USB cable only (a50-usb-ssh)
sudo sed -i 's/^user:[^:]*:/user::/' /mnt/etc/shadow
# the UI package puts ModemManager in the default runlevel; this tablet has no modem, and as the
# only service that `need`s polkit it starts a second polkitd after D-Bus already activated one,
# which OpenRC then reports as failed. D-Bus still activates both when something asks
sudo rm -f /mnt/etc/runlevels/default/modemmanager
sudo test -f /mnt/etc/a50-root
# a newer libcamera in postmarketOS's repository wins over the one built here with only a warning
sudo grep -q sun8i-a50-csi /mnt/usr/lib/libcamera.so.* ||
	{ echo "the image's libcamera lacks the A50's patches" >&2; exit 1; }
sudo install -m755 /out/cheip-shell /mnt/usr/bin/cheip-shell # built by shell/build.sh
sudo umount /mnt
# the card: an MBR with that filesystem as partition 1, which the test initramfs mounts
truncate -s $(($(stat -c %s "$rootfs") + 1048576)) /out/disk.img
echo 'start=2048, type=83' | sfdisk -q /out/disk.img
sudo dd if="$rootfs" of=/out/disk.img bs=1M seek=1 conv=sparse,notrunc status=none
rm /out/kernel.tar

#!/bin/bash
# Make the system image the boot test mounts, from the system.img that ../userspace/prepare.sh
# made: VNDK 27 for the Android 8.1 vendor, m9s.rc and the tablet's device permissions. On Linux or in WSL,
# with e2fsprogs, python3 and Docker.
#
#   prepare.sh <system.img> <vndk dir> <healthd dir> <webview.apk> <out dir>
#
# <vndk dir> holds shared/{vndk-core,vndk-sp} (AOSP prebuilts/vndk/v27,
# arm64/arch-arm-armv7-a-neon) and etc/ with llndk.libraries.27.txt and vndksp.libraries.27.txt
# from the installed Android's /system/etc. In shared/vndk-core also put libeffectsconfig.so and
# libstdc++.so from the installed Android's /system/lib/vndk-27: the vendor's audio and camera HALs
# need them and the snapshot lacks them.
#
# <healthd dir> holds, from the installed Android (Android 10): healthd (/system/bin, root only),
# android.hardware.health@1.0.so (/system/lib) and manifest_healthd.xml (/system/etc/vintf/manifest).
#
# <webview.apk> replaces the image's WebView (95): Chromium's prebuilt from AOSP, the one the
# installed Android got (../../README.md), so `adb pull /system/product/app/webview/webview.apk`.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
vndk=$(realpath "$2")
healthd=$(realpath "$3")
webview=$(realpath "$4")
tmp=$(mktemp -d "$HOME/boot-image.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
img=$tmp/system.img
cp --sparse=always "$1" "$img"

# the GSI shares equal blocks between files, which debugfs can't write around
truncate -s +384M "$img"
resize2fs "$img" >/dev/null 2>&1
e2fsck -fy -E unshare_blocks "$img" >/dev/null || [ $? -le 1 ]

# the same compiler image as the binder module's
shlib() { # <output> <gcc input>...
	docker run --rm --user "$(id -u):$(id -g)" -v "$here:$here:ro" -v "$tmp:$tmp" \
		"binder64-build:$(sha256sum "$here/../binder64/Dockerfile" | cut -c1-12)" \
		arm-linux-gnueabihf-gcc -shared -nostdlib -fPIC -O2 -Wall -Werror \
		-Wl,-soname,"${1##*/}" -o "$@"
}
shlib "$tmp/libm9s_string8.so" "$here/healthd-compat.c"
# Stand-ins for libraries the camera's vendor code lists but (bar one helper) does not use, and that
# a vendor process can't load on Android 12
mkdir "$tmp/stubs"
shlib "$tmp/stubs/libandroid_runtime.so" -x c /dev/null
shlib "$tmp/stubs/libnativehelper.so" -x c /dev/null
shlib "$tmp/stubs/libskia.so" "$here/camera-compat.c"

printf 'u:object_r:system_file:s0\0' >"$tmp/file"
printf 'u:object_r:system_lib_file:s0\0' >"$tmp/lib"
printf '\x0a\x14com.android.vndk.v27\x10\x01' >"$tmp/apex_manifest.pb"
{ (cd "$vndk/shared/vndk-core" && ls -- *.so) && ls "$tmp/stubs"; } | sort -u >"$tmp/vndkcore.libraries.27.txt"
: >"$tmp/vndkprivate.libraries.27.txt"
: >"$tmp/vndkproduct.libraries.27.txt"
cp "$vndk"/etc/{llndk,vndksp}.libraries.27.txt "$tmp/"

cmds=$tmp/debugfs
written=$tmp/written
label() { # <path in the image> <mode> <file|lib>
	printf 'set_inode_field %s mode %s\nset_inode_field %s uid 0\nset_inode_field %s gid 0\nea_set -f %s %s security.selinux\n' \
		"$1" "$2" "$1" "$1" "$tmp/$3" "$1" >>"$cmds"
}
dir() {
	echo "mkdir $1" >>"$cmds"
	label "$1" 040755 file
}
file() { # <host file> <path in the image> <file|lib>
	printf 'cd %s\nwrite %s %s\ncd /\n' "${2%/*}/" "$1" "${2##*/}" >>"$cmds"
	printf '%s %s\n' "$1" "$2" >>"$written"
	label "$2" 0100644 "$3"
}

apex=/system/system_ext/apex/com.android.vndk.v27
for d in "$apex" "$apex/etc" "$apex/lib" "$apex/lib/hw"; do dir "$d"; done
file "$tmp/apex_manifest.pb" "$apex/apex_manifest.pb" file
for f in "$tmp"/*.libraries.27.txt; do
	file "$f" "$apex/etc/${f##*/}" file
done
for f in "$vndk"/shared/vndk-core/*.so "$vndk"/shared/vndk-sp/*.so "$tmp"/stubs/*.so; do
	# a stand-in wins over the real one
	[ "${f%/*}" != "$tmp/stubs" ] && [ -e "$tmp/stubs/${f##*/}" ] && continue
	case ${f##*/} in
	*-impl.so) file "$f" "$apex/lib/hw/${f##*/}" lib ;; # passthrough HALs
	*) file "$f" "$apex/lib/${f##*/}" lib ;;
	esac
done
file "$here/m9s.rc" /system/etc/init/m9s.rc file
file "$here/ueventd.sun8iw15p1.rc" /ueventd.sun8iw15p1.rc file
debugfs -R "cat /system/build.prop" "$img" >"$tmp/build.prop" 2>/dev/null
{ echo; cat "$here/m9s.prop"; } >>"$tmp/build.prop"
echo "rm /system/build.prop" >>"$cmds"
file "$tmp/build.prop" /system/build.prop file
echo "set_inode_field /system/build.prop mode 0100600" >>"$cmds"

printf 'u:object_r:healthd_exec:s0\0' >"$tmp/healthd_exec"
dir /system/lib/m9s
file "$tmp/libm9s_string8.so" /system/lib/m9s/libm9s_string8.so lib
file "$healthd/android.hardware.health@1.0.so" /system/lib/m9s/android.hardware.health@1.0.so lib
file "$healthd/manifest_healthd.xml" /system/etc/vintf/manifest/manifest_healthd.xml file
file "$healthd/healthd" /system/bin/healthd healthd_exec
echo "set_inode_field /system/bin/healthd mode 0100755" >>"$cmds"

# Android 12 wants a 4.9.84 kernel with a few options the stock 4.9.56 lacks, and says so in a
# popup on every boot: take those demands out of the matrix for this vendor's level
matrix=/system/etc/vintf/compatibility_matrix.3.xml
debugfs -R "cat $matrix" "$img" >"$tmp/compatibility_matrix.3.xml" 2>/dev/null
python3 -I - "$tmp/compatibility_matrix.3.xml" <<'END'
import sys, xml.etree.ElementTree as ET

tree = ET.parse(sys.argv[1])
for kernel in tree.getroot().findall("kernel"):
    if kernel.get("version").startswith("4.9."):
        kernel.set("version", "4.9.56")
        for config in kernel.findall("config"):
            kernel.remove(config)
tree.write(sys.argv[1])
END
echo "rm $matrix" >>"$cmds"
file "$tmp/compatibility_matrix.3.xml" "$matrix" file

webview_dir=/system/product/app/webview
printf 'rm %s\n' "$webview_dir/webview.apk" >>"$cmds"
# code compiled ahead from the old WebView, if the image ships any, would not match
for f in $(debugfs -R "ls -p $webview_dir/oat/arm" "$img" 2>/dev/null | awk -F/ '$6 ~ /dex$|art$/ {print $6}'); do
	printf 'rm %s\n' "$webview_dir/oat/arm/$f" >>"$cmds"
done
file "$webview" "$webview_dir/webview.apk" file

debugfs -R "cat /system/framework/framework-res.apk" "$img" >"$tmp/framework-res.apk" 2>/dev/null
"$here/../wifi-overlay/build.sh" "$tmp/framework-res.apk" "$tmp/wifi-overlay.apk"
file "$tmp/wifi-overlay.apk" /system/product/overlay/treble-overlay-multilaser-m9sgo-wifi.apk file

# debugfs exits 0 whatever happens: check its messages, and each file it wrote, since it says nothing
# when the image fills up
debugfs -w -f "$cmds" "$img" >"$tmp/log" 2>&1
if grep -vE '^(debugfs|Allocated inode|$)' "$tmp/log"; then
	echo "debugfs failed" >&2
	exit 1
fi
while read -r host path; do
	debugfs -R "cat $path" "$img" 2>/dev/null | cmp -s - "$host" || {
		echo "$path is not what was written (is the image full?)" >&2
		exit 1
	}
done <"$written"
e2fsck -fn "$img" >/dev/null
libs=$(debugfs -R "ls -p $apex/lib" "$img" 2>/dev/null | grep -c '\.so')
echo "VNDK 27: $libs libraries, and $(debugfs -R "ls -p $apex/lib/hw" "$img" 2>/dev/null | grep -c '\.so') in hw/"
mkdir -p "$5"
cp --sparse=never "$img" "$5/system.img"
ls -l "$5"

#!/bin/bash
# Build binder64.ko, a second binder driver with the 64-bit protocol, for the stock 4.9.56 kernel.
#
#   build.sh <stock boot.img>          on Linux or in WSL, needs only Docker
#
# The stock kernel has 32-bit binder built in. Result: $HOME/binder64/binder64.ko and binder-test
# (test.c).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$HOME/binder64

if [ ! -f /.dockerenv ]; then
	boot=$(realpath "$1")
	mkdir -p "$work"
	image=binder64-build:$(sha256sum "$here/Dockerfile" | cut -c1-12)
	docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" "$here" >/dev/null
	exec docker run --rm --user "$(id -u):$(id -g)" -e "HOME=$HOME" \
		-v "$here:$here:ro" -v "$work:$work" -v "$boot:$boot:ro" "$image" bash "$here/build.sh" "$boot"
fi

boot=$1
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- LOCALVERSION=
kernel=$work/kernel
mod=$work/mod
# The closest public tree to the stock kernel (sunxi 4.9.56), and Android's last 4.9 binder.
pocketbook=4de72d0ecbbe4f7f1af557a1a8df8e9b262df859
ack=f9b8314c64640cd10c7b14ce9d2a11a0dc02a941

fetch() { # <file> <url>
	[ -f "$1" ] || { curl -fsSL -o "$1.part" "$2" && mv "$1.part" "$1"; }
}
mkdir -p "$work/dl" "$mod"
fetch "$work/dl/pocketbook.tgz" "https://codeload.github.com/pocketbook/kernel-b300/tar.gz/$pocketbook"
if [ ! -f "$kernel/Makefile" ]; then
	mkdir -p "$kernel"
	tar -xzf "$work/dl/pocketbook.tgz" -C "$kernel" --strip-components=1
fi
for f in drivers/android/binder.c drivers/android/binder_alloc.c drivers/android/binder_alloc.h \
	include/uapi/linux/android/binder.h; do
	b64=$work/dl/${f##*/}.b64
	fetch "$b64" "https://android.googlesource.com/kernel/common/+/$ack/$f?format=TEXT"
	case $f in
	include/*) base64 -d "$b64" >"$kernel/$f" ;;
	*) base64 -d "$b64" >"$mod/${f##*/}" ;;
	esac
done
cp "$here"/{Kbuild,config.h,binder_trace.h,deps.c} "$mod"
# The stock 4.9.56 security hooks take tasks, not credentials, and its parameter setters no
# const. deps.c starts the driver, after looking up what the kernel does not export.
sed -i -e '/security_binder_/,+1s/\(target_\)\?proc->cred/\1proc->tsk/g' \
	-e 's/const struct kernel_param \*kp)/struct kernel_param *kp)/' \
	-e 's/^static int __init binder_init(void)/int __init binder_init(void)/' \
	-e '/^device_initcall(binder_init);/d' "$mod/binder.c"
# built in, the two files were two parameter namespaces; in one module their names clash
sed -i 's/^module_param_named(debug_mask,/module_param_named(alloc_debug_mask,/' "$mod/binder_alloc.c"

# the stock kernel carries its own .config (CONFIG_IKCONFIG)
python3 -I - "$boot" >"$kernel/.config" <<'EOF'
import sys, zlib
data = open(sys.argv[1], "rb").read()
sys.stdout.buffer.write(zlib.decompressobj(31).decompress(data[data.index(b"IKCFG_ST") + 8 :]))
EOF
make -C "$kernel" -s olddefconfig
make -C "$kernel" -s -j"$(nproc)" modules_prepare
# MODVERSIONS: the module has to carry the stock kernel's symbol CRCs, not this tree's
python3 -I "$here/stock_crcs.py" "$boot" "$kernel/Module.symvers"
make -C "$kernel" -s -j"$(nproc)" M="$mod" modules 2>&1 | tee "$work/make.log"
# modpost only warns about a symbol the kernel does not export, and such a module cannot load
! grep -q ' undefined!' "$work/make.log"
modinfo -F vermagic "$mod/binder64.ko"
cp "$mod/binder64.ko" "$work/"
# the self-check, built against the same binder.h
mkdir -p "$mod/uapi/linux/android"
cp "$kernel/include/uapi/linux/android/binder.h" "$mod/uapi/linux/android/"
"${CROSS_COMPILE}gcc" -static -O2 -Wall -Werror -I "$mod/uapi" -o "$work/binder-test" "$here/test.c"

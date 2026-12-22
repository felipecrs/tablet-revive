# The root filesystem on the SD card: Alpine armv7 (the base postmarketOS is built on), as a disk
# image with one ext4 partition. Nothing ARM runs while building it, so no emulation is needed:
# apk only unpacks the packages, and the program links that their install scripts would make come
# from this x86 busybox of the same version. Built by build.sh.
FROM alpine:3.25.1 AS build
RUN apk add --no-cache busybox-extras e2fsprogs sfdisk
RUN apk add --arch armv7 --root /rootfs --initdb --no-scripts --keys-dir /usr/share/apk/keys/armv7 \
		-X https://dl-cdn.alpinelinux.org/alpine/v3.25/main \
		-X https://dl-cdn.alpinelinux.org/alpine/v3.25/community \
		alpine-base openrc busybox-extras dropbear dropbear-openrc e2fsprogs e2fsprogs-extra \
		ifupdown-ng kexec-tools sfdisk partx
RUN busybox --list-full | while read -r p; do [ -e "/rootfs/$p" ] || ln -s /bin/busybox "/rootfs/$p"; done \
	&& busybox-extras --list-full | while read -r p; do [ -e "/rootfs/$p" ] || ln -s /bin/busybox-extras "/rootfs/$p"; done
# devmem, which Alpine's busybox leaves out, from the initramfs' static busybox
COPY busybox-armhf /rootfs/usr/local/lib/busybox-a50
RUN ln -s ../local/lib/busybox-a50 /rootfs/usr/sbin/devmem
COPY overlay/ /rootfs/
RUN chmod 755 /rootfs/etc/local.d/*.start \
	# root without a password: the only ways in are the USB cable and the screen
	&& sed -i 's/^root:[^:]*:/root::/' /rootfs/etc/shadow \
	&& for s in devfs dmesg; do ln -sf /etc/init.d/$s /rootfs/etc/runlevels/sysinit/$s; done \
	&& for s in hostname bootmisc modules; do ln -sf /etc/init.d/$s /rootfs/etc/runlevels/boot/$s; done \
	&& for s in networking local dropbear; do ln -sf /etc/init.d/$s /rootfs/etc/runlevels/default/$s; done
# 256 MB, grown to the whole card at the first boot
RUN mkfs.ext4 -q -F -L a50-root -d /rootfs /part.img 256M \
	&& truncate -s 257M /disk.img && echo 'start=2048, type=83' | sfdisk -q /disk.img \
	&& dd if=/part.img of=/disk.img bs=1M seek=1 conv=notrunc status=none

FROM scratch
COPY --from=build /disk.img /disk.img

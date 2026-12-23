# The Wi-Fi test archive: the driver and firmware that build.sh puts in root/, plus iw and
# wpa_supplicant for ARM under /wifi (run them with chroot). Nothing ARM runs while building it.
FROM alpine:3.25.1 AS build
COPY root/ /root-fs/
RUN apk add --arch armv7 --root /root-fs/wifi --initdb --no-scripts --keys-dir /usr/share/apk/keys/armv7 \
		-X https://dl-cdn.alpinelinux.org/alpine/v3.25/main \
		musl iw wpa_supplicant \
	&& tar -C /root-fs -cf /wifi.tar .

FROM scratch
COPY --from=build /wifi.tar /wifi.tar

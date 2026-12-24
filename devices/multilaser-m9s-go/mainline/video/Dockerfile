# The test userland for the video engine: an armv7 Alpine root with GStreamer's V4L2 stateless
# decoders, gst-libav as Cheip OS has for software decoding, ffmpeg, and short test streams and the frame checksums that software decoding
# gives for them. Built by build.sh; nothing ARM runs while building.
FROM alpine:3.25.1 AS build
RUN apk add --arch armv7 --root /rootfs --initdb --no-scripts --keys-dir /usr/share/apk/keys/armv7 \
		-X https://dl-cdn.alpinelinux.org/alpine/v3.25/main \
		-X https://dl-cdn.alpinelinux.org/alpine/v3.25/community \
		alpine-baselayout busybox ffmpeg gstreamer-tools gst-plugins-base gst-plugins-good gst-plugins-bad gst-libav v4l-utils \
	&& busybox --list-full | while read -r p; do [ -e "/rootfs/$p" ] || ln -s /bin/busybox "/rootfs/$p"; done
# it all sits in the tablet's RAM: drop what the test never loads (GPU drivers, voices)
RUN rm -rf /rootfs/usr/lib/libLLVM* /rootfs/usr/lib/libgallium* /rootfs/usr/lib/libflite* /rootfs/var/cache/apk
RUN apk add --no-cache ffmpeg
COPY streams.sh /
RUN sh /streams.sh /rootfs/streams
COPY decode-test.sh /rootfs/
RUN tar -C /rootfs -czf /video.tar.gz .

FROM scratch
COPY --from=build /video.tar.gz /

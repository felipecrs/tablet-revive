#!/bin/sh
# Make the test streams and their reference checksums: streams.sh <dir>. The names end in the
# picture size, which decode-test.sh reads back. H.264, H.265 and VP8 decoding is bit exact by
# specification; MPEG-2's inverse DCT is not, so decode-test.sh compares it by PSNR.
set -eu
out=$1
mkdir -p "$out"
cd "$out"

# clip <name>_<WxH>.<ext> <frames> <encoder options...>: moving test picture with noise
clip() {
	file=$1 frames=$2
	shift 2
	size=${file%.*}
	ffmpeg -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=${size##*_}:rate=30,noise=alls=12:allf=t+u" \
		-frames:v "$frames" -pix_fmt yuv420p "$@" "$file"
}

h264() {
	file=$1
	shift
	clip "$file" 60 -c:v libx264 -preset medium -crf 23 "$@"
}

h264 h264-baseline_640x480.h264 -profile:v baseline
h264 h264-main_1280x720.h264 -profile:v main
h264 h264-high_1920x1080.h264 -profile:v high
h264 h264-slices_1280x720.h264 -profile:v high -x264-params slices=4:ref=4:bframes=3
h264 h264-interlaced_720x576.h264 -profile:v high -flags +ilme+ildct -x264-params tff=1
clip hevc-main_1280x720.h265 60 -c:v libx265 -preset medium -crf 26 -x265-params log-level=error
clip hevc-main_1920x1080.h265 60 -c:v libx265 -preset medium -crf 26 -x265-params log-level=error
clip mpeg2_1280x720.m2v 60 -c:v mpeg2video -b:v 8M -bf 2
clip vp8_1280x720.webm 60 -c:v libvpx -b:v 4M

for file in *.h264 *.h265 *.m2v *.webm; do
	ffmpeg -hide_banner -loglevel error -i "$file" -pix_fmt yuv420p -f rawvideo "${file%.*}.ref.yuv"
	size=${file%.*}
	ffmpeg -hide_banner -loglevel error -f rawvideo -pix_fmt yuv420p -s "${size##*_}" -i "${file%.*}.ref.yuv" \
		-f framemd5 - | awk -F', *' '!/^#/ {print $6}' >"${file%.*}.md5"
	# the raw reference is only needed where decoders may differ
	case $file in *.m2v) ;; *) rm "${file%.*}.ref.yuv" ;; esac
done

# A longer clip for the speed test: 10 s at 1080p30, about 8 Mbit/s.
mkdir -p long
cd long
clip h264_1920x1080.h264 300 -c:v libx264 -preset medium -profile:v high -b:v 8M
clip h264_1280x720.h264 300 -c:v libx264 -preset medium -profile:v high -b:v 4M
clip hevc_1920x1080.h265 300 -c:v libx265 -preset medium -b:v 6M -x265-params log-level=error
# in a container, as apps meet it
ffmpeg -hide_banner -loglevel error -y -r 30 -i h264_1920x1080.h264 -c copy app.mp4

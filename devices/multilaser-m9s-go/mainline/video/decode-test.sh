#!/bin/sh
# Runs on the tablet inside the test userland (see build.sh):
#   decode-test.sh check [file...]   decode through the video engine and compare with software
#   decode-test.sh speed             frames per second and CPU use, engine against software
set -u
# the tablet's test shell has no /usr in its PATH, and chroot keeps it
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
cd /streams

# pipeline <file>: the parser and the V4L2 stateless decoder for it
pipeline() {
	case $1 in
	*.h264) echo "h264parse ! v4l2slh264dec" ;;
	*.h265) echo "h265parse ! v4l2slh265dec" ;;
	*.m2v) echo "mpegvideoparse ! v4l2slmpeg2dec" ;;
	*.webm) echo "matroskademux ! v4l2slvp8dec" ;;
	esac
}

# I420 and packed, whatever the engine's layout and padding
hw_frames() {
	# shellcheck disable=SC2046  # the pipeline is a list of words
	gst-launch-1.0 -q filesrc location="$1" ! $(pipeline "$1") ! videoconvert ! video/x-raw,format=I420 ! fdsink fd=1
}

check() {
	[ $# -gt 0 ] || set -- *.h264 *.h265 *.m2v *.webm
	status=0
	for file in "$@"; do
		base=${file%.*}
		size=${base##*_}
		case $file in
		*.m2v)
			hw_frames "$file" >/tmp/hw.yuv 2>/tmp/err
			result=$(ffmpeg -hide_banner -f rawvideo -pix_fmt yuv420p -s "$size" -i /tmp/hw.yuv \
				-f rawvideo -pix_fmt yuv420p -s "$size" -i "$base.ref.yuv" -lavfi psnr -f null - 2>&1 |
				grep -o 'PSNR .*')
			frames=$(($(stat -c %s /tmp/hw.yuv) / (${size%x*} * ${size#*x} * 3 / 2)))
			want=$(($(stat -c %s "$base.ref.yuv") / (${size%x*} * ${size#*x} * 3 / 2)))
			if [ "$want" -gt 0 ] && [ "$frames" = "$want" ] && [ -n "$result" ]; then
				echo "$file: $frames frames, $result"
			else
				echo "$file: FAIL, $frames of $want frames, $result"
				status=1
			fi
			rm -f /tmp/hw.yuv
			;;
		*)
			hw_frames "$file" 2>/tmp/err |
				ffmpeg -hide_banner -loglevel error -f rawvideo -pix_fmt yuv420p -s "$size" -i - -f framemd5 - |
				awk -F', *' '!/^#/ {print $6}' >/tmp/hw.md5
			frames=$(wc -l </tmp/hw.md5)
			want=$(wc -l <"$base.md5")
			same=$(awk 'NR==FNR {a[FNR]=$0; next} a[FNR]==$0 {n++} END {print n+0}' "$base.md5" /tmp/hw.md5)
			if [ "$want" -gt 0 ] && [ "$same" = "$want" ] && [ "$frames" = "$want" ]; then
				echo "$file: all $want frames identical"
			else
				echo "$file: FAIL, $frames of $want frames, $same identical"
				status=1
			fi
			;;
		esac
		grep -iE 'error|warn' /tmp/err | head -5
	done
	return $status
}

# run <label> <frames> <command...>: wall time, frames per second, and busy share of all four cores
run() {
	label=$1 frames=$2
	shift 2
	read -r u0 _ </proc/uptime
	s0=$(awk '/^cpu / {print $2+$3+$4+$7+$8+$9, $2+$3+$4+$5+$6+$7+$8+$9}' /proc/stat)
	"$@" >/tmp/out 2>/tmp/err || { echo "$label: failed"; tail -3 /tmp/err /tmp/out; return 1; }
	s1=$(awk '/^cpu / {print $2+$3+$4+$7+$8+$9, $2+$3+$4+$5+$6+$7+$8+$9}' /proc/stat)
	read -r u1 _ </proc/uptime
	echo "$s0 $s1 $u0 $u1" | awk -v l="$label" -v n="$frames" \
		'{t=$6-$5; printf "%s: %d frames in %.2f s = %.1f fps, CPU %.0f %% of one core\n", l, n, t, n/t, 400*($3-$1)/($4-$2)}'
}

speed() {
	for file in long/*.h26?; do
		# shellcheck disable=SC2046
		run "$file engine" 300 gst-launch-1.0 -q filesrc location="$file" ! $(pipeline "$file") ! fakesink sync=false
		run "$file software" 300 ffmpeg -hide_banner -loglevel error -threads 4 -i "$file" -f null -
	done
}

# What apps get: GStreamer's playbin picks the decoder itself. "screen" hands the engine's buffers to
# the display engine; "cheip" converts to RGBA at the panel's width in software, as Cheip OS's
# player does (cheip-os shell/src/media.rs). Both at the clip's own 30 frames/s.
play() {
	uri=file://$PWD/long/app.mp4
	for sink in "screen:kmssink driver-name=sun4i-drm" \
		"cheip:videoconvert ! videoscale ! video/x-raw,format=RGBA,width=1024,pixel-aspect-ratio=1/1 ! fakesink sync=true"; do
		name=${sink%%:*}
		run "playbin $name" 300 gst-launch-1.0 -v playbin uri="$uri" "video-sink=${sink#*:}" audio-sink=fakesink
		grep -oiE 'v4l2sl[a-z0-9]*dec|openh264dec|avdec_[a-z0-9]+' /tmp/out | sort -u | head -3
		run "playbin $name, software" 300 env GST_PLUGIN_FEATURE_RANK=v4l2slh264dec:NONE \
			gst-launch-1.0 -v playbin uri="$uri" "video-sink=${sink#*:}" audio-sink=fakesink
		grep -oiE 'v4l2sl[a-z0-9]*dec|openh264dec|avdec_[a-z0-9]+' /tmp/out | sort -u | head -3
	done
}

"$@"

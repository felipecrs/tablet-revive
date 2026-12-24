#!/bin/sh
# Runs on the tablet inside the test userland (see build.sh):
#   decode-test.sh check [file...]   decode through the video engine and compare with software
#   decode-test.sh speed             frames per second and CPU use, engine against software
#   decode-test.sh play              GStreamer's playbin, to the screen and as Cheip OS does it
#   decode-test.sh cheip             what Cheip OS does to each frame, and what could replace it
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
# the display engine; "cheip" converts to RGBA, at most 720 wide, in software, as Cheip OS's
# player does (cheip-os shell/src/media.rs and ctl_files.rs). Both at the clip's own 30 frames/s.
play() {
	uri=file://$PWD/long/app.mp4
	for sink in "screen:kmssink driver-name=sun4i-drm" \
		"cheip:videoconvert ! videoscale ! video/x-raw,format=RGBA,width=720,pixel-aspect-ratio=1/1 ! fakesink sync=true"; do
		name=${sink%%:*}
		run "playbin $name" 300 gst-launch-1.0 -v playbin uri="$uri" "video-sink=${sink#*:}" audio-sink=fakesink
		grep -oiE 'v4l2sl[a-z0-9]*dec|openh264dec|avdec_[a-z0-9]+' /tmp/out | sort -u | head -3
		run "playbin $name, software" 300 env GST_PLUGIN_FEATURE_RANK=v4l2slh264dec:NONE \
			gst-launch-1.0 -v playbin uri="$uri" "video-sink=${sink#*:}" audio-sink=fakesink
		grep -oiE 'v4l2sl[a-z0-9]*dec|openh264dec|avdec_[a-z0-9]+' /tmp/out | sort -u | head -3
	done
}

# The first 150 frames (FRAMES) as fast as they go. Cheip converts the whole picture and then scales it
# (videoconvert ! videoscale). The other paths scale first, or use the GPU: with the frames coming
# back to the CPU, as a small change to Cheip would need, or staying there.
cheip() {
	n=${FRAMES:-150}
	# GStreamer's GL needs to be told there is no window system, and which card is the screen
	for card in /sys/class/drm/card?; do
		case $(readlink -f "$card/device/driver") in */sun4i-drm) export GST_GL_GBM_DRM_DEVICE="/dev/dri/${card##*/}" ;; esac
	done
	export GST_GL_PLATFORM=egl GST_GL_API=gles2 GST_GL_WINDOW=gbm
	# the GPU numbers mean nothing unless the renderer is the Mali and not a software one
	probe() { GST_DEBUG_NO_COLOR=1 GST_DEBUG=glcontext:4 gst-launch-1.0 -q videotestsrc num-buffers=1 ! glupload ! fakesink >/tmp/gl 2>&1; }
	probe || { export GST_GL_WINDOW=surfaceless; probe; }
	echo "GL window $GST_GL_WINDOW: $(grep -E 'GL_RENDERER|^ERROR' /tmp/gl | sed 's/.*GL_RENDERER/GL_RENDERER/' | head -3)"
	rgba='video/x-raw,format=RGBA,width=720,pixel-aspect-ratio=1/1'
	gpu='glupload ! glcolorconvert ! glcolorscale ! video/x-raw(memory:GLMemory),format=RGBA,width=720,pixel-aspect-ratio=1/1'
	for file in long/h264_1280x720.h264 long/h264_1920x1080.h264; do
		for path in "software:avdec_h264 ! videoconvert ! videoscale ! $rgba" \
			"engine:v4l2slh264dec ! videoconvert ! videoscale ! $rgba" \
			"engine, linear NV12:v4l2slh264dec ! video/x-raw,format=NV12 ! videoconvert ! videoscale ! $rgba" \
			"engine, scale first:v4l2slh264dec ! videoscale ! video/x-raw,width=720,pixel-aspect-ratio=1/1 ! videoconvert ! $rgba" \
			"engine, GPU and back:v4l2slh264dec ! $gpu ! gldownload ! $rgba" \
			"engine, GPU only:v4l2slh264dec ! $gpu" \
			"engine, passed through Cheip's bin:v4l2slh264dec ! videoconvert ! videoscale ! video/x-raw(memory:DMABuf),format=DMA_DRM,drm-format=NV12"; do
			# shellcheck disable=SC2086
			run "$file ${path%%:*}" "$n" gst-launch-1.0 -v filesrc location="$file" ! h264parse ! identity eos-after=$((n + 1)) ! ${path#*:} ! fakesink sync=false
			# the layout the decoder was asked for: NV12_32L32 is the engine's tiled one
			case $path in *v4l2sl*) echo "  decoder output: $(grep -m1 'v4l2slh264dec[0-9]*.GstPad:src: caps' /tmp/out | grep -oE '(drm-)?format=.string.[^,;]*' | tr '\n' ' ')" ;; esac
			case $path in *Cheip\'s\ bin*) echo "  the sink got DMABuf: $(grep -c 'fakesink.*sink: caps = video/x-raw(memory:DMABuf)' /tmp/out) line(s)" ;; esac
			case $path in *glupload*) echo "  frames reach the GPU as DMABuf: $(grep -c 'glupload.*sink: caps = video/x-raw(memory:DMABuf)' /tmp/out) line(s)" ;; esac
		done
	done
	# Cheip plays through playbin: does it hand those buffers on to the bin? Its soft colour balance
	# only takes frames in system memory.
	for flags in video+soft-volume+deinterlace video+soft-volume+deinterlace+soft-colorbalance; do
		run "playbin $flags, DMABuf sink" 300 gst-launch-1.0 -v playbin uri="file://$PWD/long/app.mp4" flags="$flags" \
			"video-sink=videoconvert ! videoscale ! video/x-raw(memory:DMABuf),format=DMA_DRM,drm-format=NV12 ! fakesink sync=false" audio-sink=fakesink
		grep -oE 'v4l2sl[a-z0-9]*dec|avdec_[a-z0-9]+' /tmp/out | sort -u | head -3
		echo "  the sink got DMABuf: $(grep -c 'fakesink.*sink: caps = video/x-raw(memory:DMABuf)' /tmp/out) line(s)"
	done
}

"$@"

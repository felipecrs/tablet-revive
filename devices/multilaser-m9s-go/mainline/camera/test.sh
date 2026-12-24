# Check the camera under the test kernel (see the README's Camera section). Run it with
#   tablet-revive shell --file devices/multilaser-m9s-go/mainline/camera/test.sh
# after pushing capture.c's build to /dev/capture. It prints statistics of a real frame, never
# the picture.
chmod +x /dev/capture
echo "== probe"
dmesg | grep -iE 'gc030a|csi|mipi'
cat /sys/class/video4linux/*/name
# the camera's rails, off until something streams
rails() {
	for r in /sys/class/regulator/*; do
		case $(cat $r/name) in *csi*) echo "$(cat $r/name) $(cat $r/state) $(cat $r/microvolts) uV";; esac
	done
}
sleep 2
rails
echo "== test pattern"
/dev/capture -p -n 30
echo "== clocks and rails while streaming"
/dev/capture -n 150 >/dev/null &
sleep 2
grep -E 'csi|pll-video0|pll-periph0 ' /sys/kernel/debug/clk/clk_summary
grep -E 'csi|mipi|a50-csi|660c000|6600000' /proc/interrupts
rails
wait
sleep 2
echo "== rails after streaming"
rails
echo "== live frames, longest and shortest exposure"
/dev/capture -e 496 -n 30
/dev/capture -e 6 -n 30
echo "== problems"
dmesg | grep -iE 'overflow|timed? ?out|gc030a.*(fail|error)|mipi.*(fail|error)|csi.*(fail|error)'

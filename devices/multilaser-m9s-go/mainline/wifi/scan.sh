# Runs on the tablet's test kernel: load the XR829 driver from /wifi.tar and count the networks it
# hears. Names and addresses are never printed.
#
#   tablet-revive push $HOME/$A50/out/wifi/wifi.tar /wifi.tar
#   tablet-revive shell --file wifi/scan.sh
set -e
cd /
[ -f /xr829.ko ] || tar -xf /wifi.tar
[ -d /sys/module/xr829 ] || insmod /xr829.ko
for _ in 1 2 3 4 5 6 7 8 9 10; do
	[ -d /sys/class/net/wlan0 ] && break
	sleep 1
done
grep -h SDIO_ID /sys/bus/sdio/devices/*/uevent || echo "no SDIO function found"
# without the lines that carry addresses or the chip's fuses
dmesg | grep -E '\] \[[A-Z]|mmc1|sdio|SDIO|wlan' | grep -viE '([0-9a-f]{2}:){5}|hwinfo' | tail -n 30
[ -d /sys/class/net/wlan0 ] || { echo "no wlan0"; exit 1; }
ip link set wlan0 up
found=$(chroot /wifi /usr/sbin/iw dev wlan0 scan | grep -c '^BSS ') || true
echo "wlan0 up, $found networks heard"

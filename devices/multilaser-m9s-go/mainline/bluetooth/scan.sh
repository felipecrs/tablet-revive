# Runs on the tablet's test kernel: load the XR829's Bluetooth firmware from /bt.tar, attach it
# and count the LE advertisers heard. Addresses are never printed.
#
#   tablet-revive push $HOME/$A50/out/bluetooth/bt.tar /bt.tar
#   tablet-revive shell --file bluetooth/scan.sh
set -e
cd /
[ -x /xr829-bt ] || tar -xf /bt.tar
if [ ! -e /sys/class/bluetooth/hci0 ]; then
	/xr829-bt >/xr829-bt.log 2>&1 &
	for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
		[ -e /sys/class/bluetooth/hci0 ] && break
		sleep 1
	done
	cat /xr829-bt.log
fi
[ -e /sys/class/bluetooth/hci0 ] || { echo "no hci0"; exit 1; }
/xr829-bt scan

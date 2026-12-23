# Runs on the tablet's test kernel, sent by `tablet-revive wifi-join` after wifi/scan.sh loaded the
# driver: join the network in /wpa.conf, stay connected and check that the internet answers.
# Network names and MAC addresses are never printed.
[ -d /sys/class/net/wlan0 ] || { echo "no wlan0: load the driver first (wifi/scan.sh)"; exit 1; }
mv /wpa.conf /wifi/wpa.conf || exit 1
hide() { sed -E "s/([0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}/<mac>/g; s/(ssid|SSID)=(\"[^\"]*\"|'[^']*')/\1=<hidden>/g"; }
link() { chroot /wifi /usr/sbin/iw dev wlan0 link; }

cat >/wifi/dhcp.sh <<'EOF'
#!/bin/sh
[ "$1" = bound ] || exit 0
ifconfig "$interface" "$ip" netmask "$subnet"
route add default gw "${router%% *}" dev "$interface"
mkdir -p /etc
for s in $dns; do echo "nameserver $s"; done >/etc/resolv.conf
EOF
chmod +x /wifi/dhcp.sh
# The chroot has no /dev. Without random numbers the handshake fails, reported as a wrong key.
mkdir -p /wifi/dev
[ -e /wifi/dev/urandom ] || mknod /wifi/dev/urandom c 1 9
[ -e /wifi/dev/random ] || mknod /wifi/dev/random c 1 8

killall wpa_supplicant 2>/dev/null && sleep 1
chroot /wifi /sbin/wpa_supplicant -i wlan0 -c /wpa.conf >/wifi/wpa.log 2>&1 &
wpa=$!
for _ in $(seq 20); do
	link | grep -q '^Connected' && break
	sleep 1
done
status=0
# an address only arrives once the handshake installed the keys and data flows both ways
if udhcpc -i wlan0 -n -q -t 5 -T 3 -s /wifi/dhcp.sh; then
	echo "joined"
	link | grep -E '^[[:space:]]*(freq|signal|[rt]x bitrate):'
	# the internet and not the router: some routers reject pings
	ping -c 10 -s 1400 -W 2 1.1.1.1 | tail -n 3
else
	status=1
	kill $wpa
	wait $wpa 2>/dev/null # which also flushes the log
	echo "not joined:"
	grep -E 'CTRL-EVENT|WPA:' /wifi/wpa.log | hide | tail -n 15
fi
dmesg | grep -E '_(ERR|WRN)\]' | hide | tail -n 8
rm -f /wifi/wpa.conf
exit $status

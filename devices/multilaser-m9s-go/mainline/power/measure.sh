#!/bin/sh
# Mean battery current over N seconds, one reading a second (positive: charging, negative: the
# battery is supplying). For A/B comparisons, see README.md "Power draw".
#   sh measure.sh SECONDS [LABEL]
b=/sys/class/power_supply/axp20x-battery
n=${1:-60}
i=0 sum=0 lo=999999999 hi=-999999999
while [ $i -lt "$n" ]; do
	read -r c <$b/current_now
	sum=$((sum + c))
	[ $c -lt $lo ] && lo=$c
	[ $c -gt $hi ] && hi=$c
	i=$((i + 1))
	sleep 1
done
read -r v <$b/voltage_now
read -r p <$b/capacity
read -r s <$b/status
read -r t </sys/class/thermal/thermal_zone0/temp
echo "${2:-power}: $((sum / n / 1000)) mA (min $((lo / 1000)), max $((hi / 1000))), $((v / 1000)) mV, $p% $s, $((t / 1000)) C, ${n}s"

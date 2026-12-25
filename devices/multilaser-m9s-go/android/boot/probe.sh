# What works in the booted Android. The test init feeds this to Android's shell after
# boot_completed (see ../README.md): output goes to out/probe.txt. The screenshot taken at the end
# of the run shows the Settings screen it opens.
# Wi-Fi networks are only counted: their names would say where the tablet is.
# started from outside Android's init, the shell lacks its environment: take zygote's
for pair in $(tr '\0' '\n' </proc/$(pidof zygote)/environ); do export "$pair"; done

section() { printf '\n== %s\n' "$1"; }

# a "not responding" dialog of a loaded first boot would cover the final screenshot; logcat keeps
# the report
settings put global hide_error_dialogs 1

# no Bluetooth HAL for this vendor, on Android 10 either: stop the app's crash loop
section bluetooth
pm disable-user --user 0 com.android.bluetooth

section screen
settings put system screen_off_timeout 600000
input keyevent KEYCODE_WAKEUP
wm dismiss-keyguard
sleep 5
am start -W -a android.settings.SETTINGS | grep -E "Status|TotalTime"
sleep 5
dumpsys power | grep -m1 mWakefulness=
dumpsys SurfaceFlinger | grep -m3 -E "^GLES|refresh-rate|HWC version"

section touch
getevent -pl | grep -E "name:|ABS_MT_POSITION"
dumpsys input | grep -E "Classes:|TouchInputMapper|DisplayViewport" | head -12

section "web engine"
# relros finished: the engine's native library loaded
dumpsys webviewupdate | grep -E "Current WebView package|relros"

section wifi
# false: no scans for a better access point while connected
cmd overlay lookup com.android.wifi.resources com.android.wifi.resources:bool/config_wifi_framework_enable_associated_network_selection
cmd wifi set-wifi-enabled enabled
sleep 15
cmd wifi start-scan
sleep 10
cmd wifi status | grep -m1 "Wifi is"
echo "networks in range: $(cmd wifi list-scan-results | tail -n +2 | wc -l)"

section audio
dumpsys media.audio_flinger | grep -E "Output thread|Input thread|Hardware status|Standby:" | head -10

section camera
dumpsys media.camera | grep -E "Number of (camera devices|normal camera)"

section battery
dumpsys battery | grep -E "level|status|health|temperature"

section memory
grep -E "MemTotal|MemAvailable|SwapTotal|SwapFree" /proc/meminfo

section selinux
echo "denials in logcat: $(logcat -b all -d | grep -c 'avc: *denied')"

# Last, so that the final screenshot shows a page drawn by the web engine. Nothing listens on port 1:
# the page is the engine's own error page, which needs no network.
section "web page"
am start -W -a android.intent.action.VIEW -d http://127.0.0.1:1/ 2>&1 | grep -E "Status|Activity|Error"
sleep 15

# Steps that need a human

Every point where the reviving process stopped and waited for someone's hands, with how a tool can notice it and say exactly what to do. Written while doing the Multilaser M9S-Go (Allwinner A50) so a future tool can handle each one. Add a row whenever a new one shows up.

Rule from the user (2026-12-17): never wait on a state that can be checked. Ask the device which state it is in (USB id, `fastboot getvar`, `adb get-state`), tell the user which button to press, and stop waiting when that state shows up.

| # | Situation | What the person does | How a tool detects it is done | What went wrong here |
|---|---|---|---|---|
| 1 | Windows has no driver bound to the bootloader (`VID_1F3A&PID_1010`, status Error, class "USB Developer") | Device Manager, Update driver, Browse, Let me pick, show all devices, Android Device, "Android Bootloader Interface". Once per PC | `fastboot devices` lists the device | `fastboot` saw nothing until the driver was picked by hand. A tool can only detect it (device present, status Error) and print these steps |
| 2 | USB debugging is off after a flash (a fresh system has no adb) | Settings, About, tap Build number 7 times, Developer options, USB debugging on, accept the PC key | `adb devices` shows `device` | A reflash can leave no way in: put an adb-enabled path in place before flashing |
| 3 | Fastboot is needed and adb is not available (loop, hang, no adb) | Hold power 10 to 15 s until the screen is black. Wait 5 s. Hold **Volume −** and press power; keep holding about 5 s. The screen shows the Android with its belly open | USB `1F3A:1010` present **and** `fastboot getvar product` answers `Android Fastboot` | Verified on the M9S-Go. Holding Volume − while the tablet is already looping did not work; it had to be fully off first |
| 4 | The bootloader hangs after `fastboot boot <image>` (even with the stock image) | Hold power 10 to 15 s, then power on | The fastboot USB device disappears; a hung one lists as `????????????` in `fastboot devices` and every command times out | Waited on adb for minutes while the tablet was still in fastboot. Never use `fastboot boot` on this bootloader |
| 5 | Boot loop after flashing a kernel: battery icon, power down, battery icon, ... | Hold power until it is off, then step 3, then `fastboot flash boot stock-boot.img` and `fastboot continue` | USB `1F3A:EFE8` appears for about 4 s every 14 s and nothing else; then fastboot (step 3), then adb | No crash record survived (pstore empty), so the cause is unknown. Hardware UART would show it |
| 6 | The tablet is low on battery or not charging | Plug it in, wait for 50% or more before a flash | `dumpsys battery` level | Check before every flash |
| 7 | Wi-Fi and account logins | The user types them. Never automate | The app shows the dashboard | Passwords are never typed by a tool |
| 8 | Flash approval | The user says yes to each wipe or flash | Explicit yes in chat | An Android 9 flash started without a yes was refused; one explicit yes per flash |

`tablet-revive flash-boot` (see its [README](../../tools/tablet-revive/README.md)) now automates rows 3 to 6 and 8 for a boot-image flash: it checks the battery, waits on the USB id and `fastboot getvar`, tells you when to hold the keys, prints the rollback command on every failure and refuses to flash without `--yes`. `tablet-revive screen` shows what the tablet's screen says (it wakes a dozing screen first), so nobody has to ask the user to read it out.

## Environment traps (not human steps, but each cost time)
- Git Bash rewrites `/path` arguments (`MSYS_NO_PATHCONV=1`); `wsl.exe -- bash -lc '...'` expands `$vars` early, so put scripts in files; WSL sometimes answers `WSAETIMEDOUT` once, retry.
- PowerShell and Git Bash disagree on paths and quoting. A single cross-platform binary avoids both.
- `fastboot` and `adb` clients differ per OS; the bootloader here accepts at most 32 MiB per download (`max-download-size`), `fastboot.exe` splits sparse images.
- SourceForge serves files to a `Wget` user agent on `downloads.sourceforge.net`.
- Reading the vendor kernel needs root, debugfs and `kptr_restrict` set to 0 for a moment, a JDK 25 (not 21) for Ghidra 12.2, and `mise` for both tools: see [Reading a vendor kernel](../../docs/reading-vendor-kernels.md).
- `adb exec-out su 0 ...` turned every `\n` into `\r\n` on this build (2026-12-17), which corrupted a tar of app data without any error. Write the file on the tablet and `adb pull` it; `tablet-revive backup` does, and checks the archive is whole.
- Building and installing the Wi-Fi overlay (2026-12-22), the source is in [overlay/](overlay/):
  - Build: `aapt2 compile --dir res`, then `aapt2 link -I framework-res.apk --manifest AndroidManifest.xml compiled.zip` (no `-R`: that one demands the resource already exists in the overlay's own package), then sign with the AOSP platform test key (`platform.pk8` and `platform.x509.pem` from `android10-release`; its certificate hash `b4addb29` matches the tablet's `dumpsys package android`). `jarsigner` is enough on Android 10.
  - `mise install aapt2` made an empty folder on Windows (the vfox plugin has no Windows build). Download Google's `aapt2-<version>-windows.jar` from `dl.google.com/android/maven2/com/android/tools/build/aapt2/` and check the `.sha256` next to it. The `java` shims also need `mise x java@<version> -- jarsigner` outside a project folder.
  - Install: `mount -o remount,rw /system`, copy to `/system/product/overlay/treble-overlay-*.apk`, `chmod 644`, label `u:object_r:vendor_overlay_file:s0`, `sync`, remount `ro`. toybox `chcon` has no `--reference`; a script with `set -e` stopped there and left `/system` read-write until the next command put it back.
  - Apply without a reboot: `setprop ctl.restart zygote` (framework back in about 12 s). `dumpsys overlay` shows `STATE_ENABLED_STATIC`; `cmd overlay list` does not list a static overlay as `[x]`.
  - Android 10's `PackageParser` compares `requiredSystemPropertyValue` for equality. TrebleDroid's `+pattern` values never match here, and a non-matching overlay shows in the log as `Failed to parse ...: null` right after `Skipping target and overlay pair ... required system property`.
- `adb reboot bootloader` is enough to reach fastboot while Android runs with adb; the Volume − key combination (step 3) is only for loops and hangs. `tablet-revive watch --until fastboot` took 12 s after it on 2026-12-17.

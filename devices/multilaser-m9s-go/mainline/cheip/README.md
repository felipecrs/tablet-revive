# Cheip OS on the M9S-Go

The device folder for [Cheip OS](https://github.com/cheipstudio-cmyk/cheip-os) (postmarketOS with a Rust shell), in the shape of its [`devices/samsung-jflte`](https://github.com/cheipstudio-cmyk/cheip-os/tree/main/devices/samsung-jflte). The system runs from the microSD card; the tablet's own Android is untouched.

## Build and run

```
CARD_ROOT=0 tablet-revive boot devices/multilaser-m9s-go/mainline       # the test environment, from RAM
tablet-revive card devices/multilaser-m9s-go/mainline --cheip --yes     # build the image and write it (erases the card)
tablet-revive boot devices/multilaser-m9s-go/mainline                   # starts postmarketOS on the card
ssh user@172.16.42.1                                                    # no password; only the USB cable reaches it
```

`boot` again after every power off: the tablet's `boot` partition still starts Android. The image is 1.7 GB, and writing it with the read-back takes about 9 minutes over USB.

`build.sh` needs Docker and the vendor's touch firmware (`TOUCH_FIRMWARE`, default `$HOME/tablet-private/multilaser-m9s-go/`). It builds the kernel with `../build.sh`, then runs pmbootstrap 3.13.0 in a privileged container on a pinned pmaports commit. The image stays on the computer that built it: it holds the vendor's touch firmware.

## What is here

| Path | What |
| --- | --- |
| `device.json`, `APKBUILD`, `files/` | Cheip's device package: screen scale, the serial and SSH services, the watcher reset delay |
| `device-multilaser-m9s-go/` | the postmarketOS device package, copied into pmaports' `device/testing` |
| `kernel/` | a package around the kernel `../build.sh` built, and `config-additions`: what postmarketOS and Cheip need on top of `a50.config` |
| `build.sh`, `pmos.sh`, `Dockerfile` | the image build |

## Decisions

- Cheip's released stable packages (0.6.40) are installed instead of compiling the Rust shell: they are the ones its phones update to, built for `armv7` with NEON.
- The kernel package wraps the output of `../build.sh`, so the card system runs the same kernel as the test loop. A port sent to Cheip or postmarketOS would need an `APKBUILD` that builds it from source.
- The GPU stays off: the shell picks Slint's software renderer when there is no render node.
- The USB gadget is Cheip's (`cheip-usb`: CDC NCM and serial). Root shell on TCP 2323 and `dropbear` without a password, both on the USB address only, as on the Alpine image.

## Status

Checked on the tablet on 2026-12-23:

- postmarketOS (pmaports `f4fe4e6d`, edge) boots from the card on mainline 7.4, and `ssh user@172.16.42.1` logs in.
- Cheip OS 0.6.40 draws its welcome screen at 1024x600 on `/dev/dri/card1` with the software renderer.
- It reacts to a finger: tapping went through the setup pages to the year list on the date page, the taps landed where they should and the picture looked normal.
- The root partition grows to the whole 8 GB card. With the shell running, 834 of 980 MB of RAM are available.

Limits:

The image checked above was built before the kernel had the power button, sound, Wi-Fi and battery patches, and it has not been rebuilt with them.

- Cheip wakes the screen only with the power button, so the image sets the screen timeout to "Never" (`files/data.json`). TODO: drop that once Cheip is seen to wake with the port's power key (`patches/power/`). If the screen does go black, write `0` to `/sys/class/backlight/*/bl_power` and restart `cheip-shell`.
- The kernel has no netfilter, so the image is installed without postmarketOS's firewall.
- No Wi-Fi, sound or battery reading in that image. The `bluetooth` and `modemmanager` services fail, and the clock starts in 1970.

## Issue not filed yet

For [alpine/aports](https://gitlab.alpinelinux.org/alpine/aports/-/issues) (none found on 2026-12-23): "testing/wl-clipboard-x11: 5-r4 cannot be installed". On armv7 edge, `apk add py3-pyclip` fails with `wl-clipboard-x11-5-r4: conflicts: wl-clipboard-x11-5-r4[cmd:xclip]`: the package provides `cmd:xclip` and `cmd:xsel` twice, from its `provides=` line (added in [!34090](https://gitlab.alpinelinux.org/alpine/aports/-/merge_requests/34090)) and from abuild's own `cmd:xclip=5-r4`. Removing the line is the likely fix (not tried). `apk add py3-pyclip xclip` works, and `pmos.sh` does that until it's fixed.

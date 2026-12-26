# Cheip OS on the M9S-Go

The device folder for [Cheip OS](https://github.com/cheipstudio-cmyk/cheip-os) (postmarketOS with a Rust shell), in the shape of its [`devices/samsung-jflte`](https://github.com/cheipstudio-cmyk/cheip-os/tree/main/devices/samsung-jflte). The system runs from the microSD card, or without one from RAM; the tablet's own Android is untouched.

## Build and run

```
tablet-revive boot devices/multilaser-m9s-go/mainline                   # the test environment, from RAM
tablet-revive card devices/multilaser-m9s-go/mainline --cheip --yes     # build the image and write it (erases the card)
tablet-revive boot devices/multilaser-m9s-go/mainline --card            # starts postmarketOS on the card
tablet-revive wifi-join devices/multilaser-m9s-go/mainline              # optional: asks on the PC for a network
ssh user@172.16.42.1                                                    # no password; only the USB cable reaches it
```

`boot` again after every power off: the tablet's `boot` partition starts Android, or the system on [internal storage](../README.md#internal-storage), not the card. The image is 1.7 GB, and writing it with the read-back takes about 9 minutes over USB.

Without a card, `tablet-revive boot devices/multilaser-m9s-go/mainline --ram` runs the same system from RAM: it builds the image, copies its root into compressed RAM (zram) on the test kernel and switches to it. Nothing done there survives a reboot, and what is written takes RAM from the 1 GB the tablet has. Checked on the tablet on 2026-12-24: the command took about 12 minutes, 6 of them building the image, and ended with `/` on zram. With the shell up, the 1.6 GB root took 459 MB of RAM and about 270 MB stayed available (measured that night on the same system set up by hand).

`build.sh` needs Docker and the vendor's touch, Wi-Fi and Bluetooth firmware (`TOUCH_FIRMWARE` and `XR829_FIRMWARE`, both under `$HOME/tablet-private/multilaser-m9s-go/` by default). It builds the kernel with `../build.sh`, the Wi-Fi driver with `../wifi/build.sh`, `xr829-bt` with `../xr829-bt/build.sh` and the shell with `shell/build.sh`, then runs pmbootstrap 3.13.0 in a privileged container on a pinned pmaports commit. The image stays on the computer that built it: it holds the vendor's firmware.

## What is here

| Path | What |
| --- | --- |
| `device.json`, `APKBUILD`, `files/` | Cheip's device package: screen scale, software video decoding (see [Video engine](../README.md#video-engine-2026-12-24)), the serial, SSH and Bluetooth services (the latter first loads the Wi-Fi driver with its MAC address, retrying a chip that missed its start), and at boot the reset delay, the sound routing and the clock write-back; a firewall rule and a NetworkManager setting |
| `device-multilaser-m9s-go/` | the postmarketOS device package, copied into pmaports' `device/testing` |
| `kernel/` | a package around the kernel `../build.sh` built, and `config-additions`: what postmarketOS and Cheip need on top of `a50.config` |
| `build.sh`, `pmos.sh`, `Dockerfile` | the image build |
| `shell/` | Cheip's shell rebuilt with the changes the installed release lacks |
| `libcamera/` | patches for postmarketOS's libcamera, which `pmos.sh` rebuilds with them (see [Camera](../README.md#camera-2026-12-25)) |
| `gc030a-tuning.py` | makes `files/gc030a.yaml`, the camera's colours and lens shading, from the stock firmware (see [Picture quality](../README.md#picture-quality-2026-12-26)) |

## Decisions

- Cheip's released stable packages (0.6.40) are installed: they are the ones its phones update to, built for `armv7` with NEON. Only the shell's binary is replaced, by the same release built by `shell/build.sh` with `shell/*.patch` (today: a camera preview a VGA sensor can give), with the features of the release's `APKBUILD`: no Skia renderer, which `cheip-session` does not use on this tablet. It also lacks the Telegram key that Cheip's release build takes from its repository's secrets ([`TG_API_ID`, `TG_API_HASH`](https://github.com/cheipstudio-cmyk/cheip-os/blob/548d236b2118a703c59fd9cd0c6af5f999d900b7/.github/workflows/release.yml#L92-L97)), so its Telegram app asks each user for their own. An update from Cheip puts its own binary back.
- The kernel package wraps the output of `../build.sh`, so the card system runs the same kernel as the test loop. A port sent to Cheip or postmarketOS would need an `APKBUILD` that builds it from source.
- The shell renders with the GPU when `/dev/dri/renderD128` exists, and `/var/lib/cheip/gpu-ui-off` forces Slint's software renderer (see [GPU](../README.md#gpu-2026-12-23)). The display is `/dev/dri/card2`: `lima` takes `card1`.
- The USB gadget is Cheip's (`cheip-usb`: CDC NCM and serial). Root shell on TCP 2323 and `dropbear` without a password, both on the USB address only, as on the Alpine image. Linux takes a packet for any of its addresses on any interface, so `files/a50.nft` drops traffic to `172.16.42.1` that does not come over USB, before postmarketOS's rules (which accept ssh everywhere) see it.
- Cheip's own remote-repair login is off (`/var/lib/cheip/remote-off`): it would let its developer's key in as root over the cable, and its `dropbear` competed for port 22.
- The firewall is postmarketOS's (`nftables`, which normally comes with `postmarketos-base-ui`, not installed here). It needs `CONFIG_IPV6`, which `sunxi_defconfig` leaves off.

## Status

Checked on the tablet on 2026-12-23, on a card written from this image and started with `boot --card` (from the bootloader, not `kexec`). The Wi-Fi module was then rebuilt from clean, copied to the card (same SHA-256 as in the rebuilt image) and booted again.

- postmarketOS (pmaports `f4fe4e6d`, edge) boots on mainline 7.4, and Cheip OS 0.6.40 draws on the screen. That run had no GPU yet (software renderer, `card1`); with it, see [GPU](../README.md#gpu-2026-12-23).
- Wi-Fi: the driver loads with the address from the chip ID and NetworkManager keeps it. Scans found 4 networks, also after three NetworkManager restarts and after the radio was turned off and on. The shell's user may scan, join and save networks. `wifi/join.sh` saved a correct profile for a made-up network.
- The driver's scan fix: 11 scans lost their interface during NetworkManager restarts and nothing hung. Without the fix, one did.
- Sound: after boot, the microphone records a 1 kHz tone from the speaker at 5 times the level of silence (mean amplitude 4509 against 854), and the Master control is the headphone volume.
- Battery: `axp20x-battery` reports level and state, and the lock screen shows the battery icon charging.
- Power key: Cheip turns the screen off and on for `KEY_POWER`. The check wrote the event into the PMIC key's input device; that the key itself sends it was checked by hand before (see [`../README.md`](../README.md#battery-charging-and-power-key-2026-12-23)).
- Clock: the RTC was unset (it read 2022). After it was set once, the time was right to the second after a cold boot, and the lock screen showed the date with no network.
- Firewall: `nftables` runs postmarketOS's rules and ours.
- On the first image the same day, not repeated on this one: `ssh user@172.16.42.1` logs in (its `dropbear` runs here too), the shell reacts to a finger, and the root partition grows to the whole 8 GB card.

Limits:

- Joining a real network from this image was not tried: it needs the user to type its password (`wifi-join` or the shell's settings).
- The rule that keeps the USB logins off the Wi-Fi was not tested from a network.
- The clock is right only after a first network time sync (or setting it by hand), which the RTC then keeps. It was 86 s slow after an hour in Android, cause not looked into; a network sync corrects it.
- The volume is not saved across reboots.
- The speaker plays the right channel only (it is wired to it), so a sound on the left channel alone is silent on it. Mixing both into it would make headphones mono too; not decided.
- The image with Bluetooth, the headphone jack, the volume keys and the accelerometer in its kernel was built on 2026-12-23 and has not been booted from a card: the SD card in the tablet stopped accepting writes (see [`../../manual-steps.md`](../../manual-steps.md)). Its files, laid over the card's older image in RAM and started from the merged kernel, put the Cheip shell on the screen (seen by eye, 2026-12-23); nothing else of it was checked. Everything above was checked on images from before them.
- The camera gives 632×480 (the sensor is VGA), and was not checked from a card (see [Camera](../README.md#camera-2026-12-25) for what was checked from internal storage). The shell used in that check was built by the steps of `shell/build.sh`, run by hand. The script then ran from start to finish on its own (2026-12-25, with two extra `docker run` flags to get past a broken network in that computer's WSL), and its binary showed the camera on the tablet and saved a photo. An image from `build.sh`, with that shell and libcamera in it, gave 10 frames through libcamera from RAM (2026-12-25; counted, not looked at).
- `pmos.sh` keeps ModemManager out of the boot (there is no modem). As the only service that needs `polkit`, it made OpenRC start a second `polkitd` after D-Bus had started one, which then showed as a failed service. On the image without it, from internal storage, no service had crashed (2026-12-25). Before the kernel had Bluetooth, the `bluetooth` service failed as well.
- Switching Bluetooth off and on in Cheip resets the chip, so `a50-bluetooth` loads its firmware again and Bluetooth comes back a few seconds later (BlueZ powers it on by itself, its `AutoEnable` default). Not tried from the card.
- Cheip's helper keeps the CPU at 787 MHz or more with the screen on. With the screen off it takes two cores offline, caps the clock at 720 MHz and puts Wi-Fi in power save (read from `cheip-helper`). From RAM on 2026-12-24 all four cores stayed online with the screen off, because `cpu-apply` ends early ([Power draw](../README.md#power-draw-2026-12-25)). The 720 MHz cap and Wi-Fi power save were not checked.

## Battery protection

This image stops charging at 80 % by default (chosen on 2026-12-25). Cheip's releases have no charge limit setting, so another level is a number from 50 to 100 in `~/.local/share/cheip/charge-limit`; `100` is off, and no file, or anything else in it, is 80. It is the file of Cheip's Redmi Note 7 port, and `files/a50.start` writes the level to the kernel's `charge_control_end_threshold` ([`../README.md`](../README.md#battery-protection-2026-12-24)). The file is lost at each restart from internal storage, so 80 is what a restart gives. From internal storage the threshold read 80 and a full battery was not charging (2026-12-25). Not run from a card yet.

The setting itself is written: [Protect battery](https://github.com/felipecrs/cheip-os/tree/shell-protect-battery) on Cheip's Battery page offers Off, 80, 85, 90 and 95 where the kernel has `charge_control_end_threshold`. Its root helper saves the level and applies it again at each start. Tried on the tablet from RAM (2026-12-24, full and on USB power): each choice set the threshold, and a shell restart applied the saved one again.

TODO: remove the file and its loop in `files/a50.start` once this image ships a Cheip release with that setting ([cheip-os#430](https://github.com/cheipstudio-cmyk/cheip-os/pull/430), a draft).

## Keeping settings across restarts

From internal storage the writable layer is RAM, so a restart drops Wi-Fi networks, Cheip's settings and files. None of these is chosen or built yet (2026-12-25):

| Way | Cost | Risk |
| --- | --- | --- |
| A microSD card holds the writable layer | A new card (the one in the tablet is write-protected for good, [`../../manual-steps.md`](../../manual-steps.md)) and someone to put it in; some code in `initramfs/init.c`. Recommended | Low: a card wears out, internal storage stays untouched |
| The PC saves them over USB and puts them back | A `tablet-revive` command. Only with the PC plugged in, and run after each restart | Wi-Fi passwords end up in a file on the PC |
| Built into the image from a gitignored folder | Little code, but each change means a new image pushed from Android (about 5 minutes, plus switching `boot` back to Android where it holds mainline). Changes made on the tablet are still lost | Wi-Fi passwords are readable in the image on `/cache` |
| Writing to internal storage | The NAND driver would have to write through Allwinner's translation layer: a lot of work | High: one bad write can break its tables or the boot loader, and nothing on the tablet can repair that over USB ([Writing](../README.md#writing)) |

## Browser

Cheip Web closed by itself a few seconds after opening (2026-12-24: cheip-shell 0.6.40, webkit2gtk-6.0 2.54.4-r1, started with `boot --ram`). WebKit runs its helpers under bubblewrap, and the kernel had no user or IPC namespaces, so the first helper failed and WebKit aborted the whole browser:

```
bwrap: Creating new namespace failed, likely because the kernel does not support user namespaces.
** (cheip-web:2333): ERROR **: Failed to fully launch dbus-proxy: Child process exited with code 1
```

`kernel/config-additions` now sets `USER_NS`, `SYSVIPC` and `IPC_NS`. postmarketOS asks for them in every kernel (pmaports `kconfigcheck.toml`, `category:default`). Upgrading doesn't help: neither the release notes of Cheip 0.6.41 to 0.6.46 nor those of WebKitGTK 2.54.5 mention the sandbox.

The cost: any local program can now make its own user namespace and hold `CAP_NET_ADMIN` inside it, which opens kernel code that only root reached before (a common way to root on Linux). No security module is configured to limit it.

These options change the kernel's module versions, so a card written without them boots without Wi-Fi (`xr829.ko` is refused): write it again with `card --cheip`.

Checked on 2026-12-24 (in the first two, with the browser started from a root shell):

- On the tablet with the old kernel, it failed as above. With only `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1` added, it was still running after 76 s. That turns WebKit's sandbox off, so it was only a test.
- In QEMU, with a kernel for its `virt` machine built from the same tree and config, it ran for 6 minutes with the sandbox on, its test page counting up the whole time. With `/proc/sys/user/max_user_namespaces` then set to 0, it aborted the same way.
- On the tablet with the new kernel (started with `boot --ram`), `/proc/self/ns` lists `user` and `ipc`, and the person using it reported that the browser works.

The browser also draws on the CPU: GTK gets no GL context (`No EGL configuration available`), so WebKit turns hardware acceleration off. Not looked into.

## Issues not filed yet

For [alpine/aports](https://gitlab.alpinelinux.org/alpine/aports/-/issues) (none found on 2026-12-23): "testing/wl-clipboard-x11: 5-r4 cannot be installed". On armv7 edge, `apk add py3-pyclip` fails with `wl-clipboard-x11-5-r4: conflicts: wl-clipboard-x11-5-r4[cmd:xclip]`: the package provides `cmd:xclip` and `cmd:xsel` twice, from its `provides=` line (added in [!34090](https://gitlab.alpinelinux.org/alpine/aports/-/merge_requests/34090)) and from abuild's own `cmd:xclip=5-r4`. Removing the line is the likely fix (not tried). `apk add py3-pyclip xclip` works, and `pmos.sh` does that until it's fixed.

For [pmbootstrap](https://gitlab.nura.eco/nura/pmbootstrap/-/issues), seen on 2026-12-23 with 3.13.0 (`main` at `c062aa7` has the same code): "install fails with `Key provides specified twice in block` on `ocaml-compiler-libs`". Alpine edge's armv7 index now splits that package's `p:` field over two lines (32716 and 3139 characters), and `ApkPackage.from_apkindex_block` rejects a repeated key. `pmbootstrap-split-fields.patch` joins the lines for `provides` and `depends`, and `pmos.sh` applies it until it's fixed.

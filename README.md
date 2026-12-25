# tablet-revive

Bringing old Android tablets back to use: a newer Android, a patched vendor kernel or mainline Linux. Each tablet has its own folder, and a small Rust tool does the steps that would otherwise be done by hand.

The tool and these guides flash and erase real hardware. A mistake can brick a tablet, and there is no warranty.

## Devices

| Device | Model codes | SoC, RAM | What works | Not yet |
| --- | --- | --- | --- | --- |
| [Multilaser M9S-Go](devices/multilaser-m9s-go/README.md) | NB326, ML-JI09 | Allwinner A50 (`sun8iw15p1`), 1 GB | Android 10 GSI with a fix for its touch freezes. [Mainline Linux 7.4](devices/multilaser-m9s-go/mainline/README.md) from RAM, a microSD card or internal storage (read-only), with [Cheip OS](devices/multilaser-m9s-go/mainline/cheip/README.md) on the card: display, touch, USB, SD, four cores, GPU, Wi-Fi, sound, battery, power key, temperature and CPU speed; screen rotation from RAM. Bluetooth, keys, video decoding and the camera (raw frames only) work on the test kernel | Camera pictures, suspend, video decoding in Cheip's player; keys and headphones untried in Cheip |

## Quick start

You need Rust, `adb` and `fastboot` on `PATH`, and Docker (inside WSL on Windows) for builds. On Linux, also `libudev-dev`.

```
cargo install --path tools/tablet-revive
tablet-revive states          # the USB ids the tablet shows
tablet-revive watch           # follow its USB state
tablet-revive boot            # build the mainline kernel and run it from RAM (flashes nothing)
```

Run these inside the repository. With more than one device, say which with `--device devices/<vendor>-<model>`, `TABLET_DEVICE`, or by running inside its folder. All commands are in the [tool's README](tools/tablet-revive/README.md).

Before you flash anything, read [Reviving an old tablet](docs/reviving-an-old-tablet.md). A bad flash can brick a tablet.

## Add a device

1. Copy [devices/_template](devices/_template) to `devices/<vendor>-<model>/`, lowercase with hyphens.
2. Follow [Reviving an old tablet](docs/reviving-an-old-tablet.md), writing what you find in the folder's `README.md` and `manual-steps.md`.
3. Put the measured values in its `device.toml`. CI refuses typos.
4. Add a row to the table above.

## Layout

```
devices/<vendor>-<model>/   one tablet
  device.toml               values the tool reads
  README.md                 facts, quirks, how to restore the stock firmware
  manual-steps.md           steps that need a person
  mainline/                 kernel patches, build scripts, test system (if ported)
  overlay/                  Android overlays (if any)
devices/_template/          start of a new device
docs/                       guides for any tablet
tools/tablet-revive/        the tool
tools/kernel-reading/       decompiling a vendor kernel
```

Agents working here: read [AGENTS.md](AGENTS.md).

## License

MIT ([LICENSE](LICENSE)), except each device's `mainline/` folder: it is Linux kernel work under GPL-2.0 ([text](devices/multilaser-m9s-go/mainline/LICENSE)). A file's own SPDX header wins.

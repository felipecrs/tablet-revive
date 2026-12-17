# Reviving an old Android tablet

A playbook for turning an old tablet into a dashboard or kiosk, written from the [Multilaser M9S-Go](../devices/multilaser-m9s-go/README.md) (Android 8.1 to a patched Android 10) and meant for the next one. Humans and agents can both follow it. Each device keeps its own page for what differs; this page holds what doesn't.

Rules that held every time:

- One explicit yes from the owner per flash or wipe. A tool flashes only with `--yes`.
- Passwords, Wi-Fi keys and logins are typed by the owner, never by a tool.
- Poll the real state (USB id, `fastboot getvar`, `adb get-state`) and never wait blindly on adb.
- Anything that took manual work or a struggle becomes a command in [`tablet-revive`](../tools/tablet-revive/README.md) and a row in the device's `manual-steps.md`.
- Firmware, partition dumps, backups, serials and MACs stay out of the repository.

## Preconditions: do these first, in this order

### 0. Get the original firmware

It is the way back when a flash goes wrong, and the source for the kernel, the vendor partition and the bootloader pieces you will need to read.

1. Look for the vendor's own package or flash tool on its support page (for the M9S-Go: an Allwinner IMAGEWTY package, 34 items, from Multilaser).
2. Check that it is what it claims: its version string matches `ro.build.display.id` on the tablet, and its items unpack and read.
3. Note the source and the version in the device page. Keep the file outside the repository.

If the vendor offers none, step 1 dumps what it can from the tablet itself. That gives a way back for the partitions you saved, not a full firmware. Not tried here yet.

Done when: you have a firmware file that matches the tablet's build, or a written reason why you don't.

### 1. Root the original firmware, inspect it and back everything up

Root lets you read what no vendor tool shows, and it lets you capture the tablet before the first flash changes it. Verified on the M9S-Go:

1. Patch the stock `boot.img` with Magisk on a PC and `fastboot flash boot` it. Android keeps booting (`verifiedbootstate` stays `orange`).
2. Magisk v31.1 has no prompt: `adb shell su` answers "Permission denied" until the Shell entry is ticked in the app's Superuser tab.
3. Save, outside the repository, with a `SHA256SUMS` file:
   - the stock boot image (the rollback) and every partition by name from `/dev/block/by-name`. Root `dd` over `adb exec-out` can stall silently past about 300 MiB, so check that the file keeps growing;
   - `getprop`, the kernel config, `/proc/cmdline`, mounts, the partition table and the package list;
   - each app's data: `tablet-revive backup <folder> --wifi`.
4. Confirm the way back: `fastboot flash boot stock-boot.img` boots the tablet.

The backup folder holds logins and the Wi-Fi password. Mark it private and never publish it.

Done when: the stock boot image and the partition table are saved, and the rollback is a command you have run.

## Then

2. **Read the device.** SoC, 32 or 64 bit, RAM, GPU, A-only or A/B, vendor level, bootloader lock state, which key enters fastboot. The device page lists the facts to collect; the M9S-Go page is the model.
3. **Pick the software.** A GSI needs Treble and a compatible vendor, and the binder width of the stock kernel decides how far up you can go. Android 12 and later images need 64-bit binder, which the M9S-Go's 32-bit kernel lacks, so it stops at Android 10 there.
4. **Fix what breaks.** Read the vendor kernel instead of guessing: [Reading a vendor kernel](reading-vendor-kernels.md). The M9S-Go's freezes were a four-word kernel patch found that way.
5. **Flash.** `tablet-revive flash-boot` for a boot image; `system` and the rest by the device page's steps.
6. **Bring the data back.** `tablet-revive restore <folder> --wifi --yes` installs the app, makes it device owner again and puts its data back, so nothing has to be configured twice. Verified on the M9S-Go only as far as unpacking and ownership on a scratch folder; the first real restore after a flash is the real test.
7. **Hand it over.** The checklist is in the device page.

## Maintenance access on a kiosk tablet

A kiosk dashboard has no sidebar, so plan the way back in before you hand the tablet over:

- **Fully's menu:** swipe in from the left edge (hold briefly at the edge with gesture navigation). With kiosk mode on, it asks for the PIN first. Fully's menu cannot take custom entries; its documented place for bookmarks is the Universal Launcher page (`fully://launcher`), which an action-bar button can open ([Fully docs](https://www.fully-kiosk.com/docs/en/faq/bookmarks), read 2026-12-17).
- **Remote Admin:** `http://<tablet-ip>:2323` in a browser on the same network, with the Remote Admin password. It has a "Load Start URL or another URL" button; the same call is `/loadUrl` in the [REST API](https://www.fully-kiosk.com/docs/en/api/rest).
- **adb, no password:** `tablet-revive load-url /some/page` opens a page on the start URL's host, and `tablet-revive load-url` goes back to the start URL.

Turn off any setting in the web app that suspends its connections in the background.

## Commands

| Command | Does |
|---|---|
| `states`, `watch --until <state>` | Show and follow the tablet's USB state, and warn on a boot loop |
| `load-url [/path or URL]` | Make Fully Kiosk load a page over adb without its password; no argument returns to the start URL |
| `screen --out file.png` | Wake the tablet and save a screenshot (can show private data: delete it) |
| `backup <folder> [--wifi]` | Save an app's data, its apk and its device-owner setup |
| `restore <folder> [--wifi] [--dry-run] --yes` | Put that back after a reflash |
| `boot-patch in out --kernel-base .. --patch ..` | Patch instruction words in a boot image's kernel and fix its id |
| `flash-boot image --rollback stock --dry-run`, then `--yes` | The whole boot flash cycle with every precondition checked |

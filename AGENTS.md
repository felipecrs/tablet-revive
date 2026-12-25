# Agent instructions

Tools and notes for reviving old Android tablets. The layout is in [README.md](README.md). You work on real hardware that can be bricked, and often nobody is next to it.

## Safety

- Never write boot0, U-Boot or any bootloader partition, and never tick a flash tool's partition checkboxes. A tablet with a broken bootloader may not come back.
- Flash or wipe only after the user said yes in chat to that one flash. Only then pass `--yes` (`flash-boot`, `restore`, `card`).
- Back up before the first change: the stock firmware, the partitions and the app data ([how](docs/reviving-an-old-tablet.md)).
- Take the lock before touching the tablet, and leave it running what its `boot` partition starts when you are done (`tablet-revive android` where that is Android).
- The user is often away. Ask before any step that needs their eyes or hands, and keep working on what doesn't.
- Never wait blindly. Ask the device its state (`tablet-revive watch`, `adb get-state`, `fastboot getvar`).
- Pass `-s <serial>` to `adb`. Other Android devices, such as a TV, may be on the network. (`tablet-revive` picks the only USB device by itself.)
- Passwords and logins are typed by the user, never by you or a tool.
- Don't guess how vendor code works. Read its source or decompile it (`tablet-revive decompile`: zword first, Ghidra for what is missing). See [Reading a vendor kernel](docs/reading-vendor-kernels.md).

## Sharing one tablet

Several sessions may use one tablet. Each sets `TABLET_OWNER=<name>`.

```
tablet-revive lock                  # who holds it and who waits
tablet-revive lock <name> --wait    # stand in line, then hold it for 30 minutes
tablet-revive lock <name> --wait -- <command>   # hold it while the command runs, then unlock
tablet-revive unlock <name>
```

- Hold it only while you use the tablet. Build first, lock after, and unlock before you end your turn or wait on anything.
- Lock again to renew. `--first` jumps the line, for a short job someone is waiting on.
- Use one installed copy (`cargo install --path tools/tablet-revive`). The lock file's name and format must not change: older copies read it.
- `boot`, `dev`, `card` and `check` build in `$HOME/<work>`, where `work` comes from `device.toml` (`a50`). Set the variable of that name in capitals (`A50=<name>`) to build apart from another session.

## Privacy

Treat this repository as public, history included. Never commit serial numbers, MAC addresses, SSIDs, names of people, public hostnames, tokens, passwords, vendor files (firmware, blobs, partition dumps, APKs, modules), or anything about the home a tablet is used in (where it is, what it controls, who uses it). Private `192.168.x.x` addresses and the owner's name and email in commits and license notices are fine. Copyright lines in kernel patches stay. Private notes go in `AGENTS.local.md` (gitignored).

No AI attribution in commits, pull requests, docs or code.

## Code and builds

- Builds run in Docker, inside WSL on Windows. Install nothing else on the computer.
- Python: `uv`, not `pip`.
- The tool, from `tools/tablet-revive`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. CI runs them on Linux and Windows.
- A value that differs between tablets goes in `device.toml`, not in the code.

## Devices and docs

- One folder per tablet. To add one, follow [README.md](README.md#add-a-device).
- What holds for any tablet goes in `docs/`; what is true of one goes in its folder.
- Write verified facts with the date and how you checked. Mark what you couldn't verify.
- A step that needed a person or cost a struggle becomes a tool command and a row in the device's `manual-steps.md`.
- A mainline driver goes in `mainline/patches/<topic>/` with a section in `mainline/README.md`. Topics apply in alphabetical order after the base patches, `patches/test/` last. Anything else for it goes in `mainline/<topic>/`.
- Mark a workaround for someone else's bug with a `TODO` and the issue's link.

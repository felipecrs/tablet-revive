//! Run a newer Android's userspace on the tablet, next to the Android that is installed. The folder
//! comes from the device's `android/userspace/prepare.sh`: a system image, its APEXes and the
//! scripts that mount them. Nothing is flashed; the mounts live in a namespace of their own.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::device::{adb, adb_args, push, push_new, tablet_dir};

/// Copies the folder over, loads the 64-bit binder module and runs the checks inside the newer
/// Android. The copy is deleted after a run that passed, and kept after one that did not, so that
/// the next run does not copy it all again.
pub fn run(serial: &str, dir: &Path) -> Result<()> {
    let tmp = tablet_dir(dir, "userspace-")?;
    let serial = Some(serial);
    adb(serial, &["shell", &format!("mkdir -p {tmp}/apex")])?;
    push_new(serial, &dir.join("system.img"), &tmp)?;
    let apexes = dir.join("apex");
    for entry in std::fs::read_dir(&apexes).with_context(|| format!("{}", apexes.display()))? {
        push_new(serial, &entry?.path(), &format!("{tmp}/apex"))?;
    }
    // small, and they change between runs
    for name in ["hello.dex", "device.sh", "inside.sh", "binder64.ko"] {
        push(serial, &dir.join(name), &tmp)?;
    }
    let script = format!(
        "su 0 sh -c '[ -e /dev/binder64 ] || insmod {tmp}/binder64.ko; sh {tmp}/device.sh {tmp}'"
    );
    // not captured: the checks print as they go
    let status = Command::new("adb")
        .args(adb_args(serial, &["shell", &script]))
        .status()
        .context("running adb")?;
    ensure!(status.success(), "a check failed; the files stay in {tmp}");
    // never delete through a mount that leaked out of the namespace
    let clean = format!("grep -q {tmp} /proc/mounts && exit 1; su 0 rm -rf {tmp}");
    adb(serial, &["shell", &clean]).with_context(|| format!("not deleting {tmp}"))?;
    Ok(())
}

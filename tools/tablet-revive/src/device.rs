//! Commands that drive adb and fastboot (Android platform-tools must be on PATH): look at the
//! screen, and flash a boot image with every precondition checked and every wait on a real state.

use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use sha1::{Digest, Sha1};

use crate::current_states;
use crate::profile::{Profile, Usb};

const BOOT_MAGIC: &[u8] = b"ANDROID!";

/// Runs a tool and returns stdout plus stderr (fastboot prints its answers on stderr).
fn run(prog: &str, args: &[String]) -> Result<String> {
    let out = Command::new(prog)
        .args(args)
        .output()
        .with_context(|| format!("running {prog}: is Android platform-tools on PATH?"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    ensure!(
        out.status.success(),
        "{prog} {} failed: {}",
        args.join(" "),
        text.trim()
    );
    Ok(text)
}

pub(crate) fn adb_args(serial: Option<&str>, args: &[&str]) -> Vec<String> {
    serial
        .into_iter()
        .flat_map(|s| ["-s".to_string(), s.to_string()])
        .chain(args.iter().map(|a| a.to_string()))
        .collect()
}

pub(crate) fn adb(serial: Option<&str>, args: &[&str]) -> Result<String> {
    run("adb", &adb_args(serial, args))
}

fn wakefulness(dumpsys_power: &str) -> &str {
    dumpsys_power
        .lines()
        .find_map(|l| l.trim().strip_prefix("mWakefulness="))
        .unwrap_or("unknown")
}

fn battery_level(dumpsys_battery: &str) -> Option<u8> {
    dumpsys_battery
        .lines()
        .find_map(|l| l.trim().strip_prefix("level:")?.trim().parse().ok())
}

/// Saves a PNG of the tablet's screen, waking it first if it is dozing (the wake key presses
/// nothing). The picture can show private data: keep it out of the repository and delete it.
pub fn screen(serial: Option<&str>, out: &Path) -> Result<()> {
    let power = adb(serial, &["shell", "dumpsys power"])?;
    let before = wakefulness(&power).to_string();
    if before != "Awake" {
        adb(serial, &["shell", "input keyevent KEYCODE_WAKEUP"])?;
        sleep(Duration::from_secs(4));
    }
    let png = Command::new("adb")
        .args(adb_args(serial, &["exec-out", "screencap", "-p"]))
        .output()
        .context("running adb")?;
    ensure!(
        png.stdout.starts_with(b"\x89PNG"),
        "adb did not return a PNG: {}",
        String::from_utf8_lossy(&png.stderr)
    );
    std::fs::write(out, &png.stdout).with_context(|| format!("writing {}", out.display()))?;
    println!(
        "screen was {before}; saved {} bytes to {}",
        png.stdout.len(),
        out.display()
    );
    Ok(())
}

pub struct FlashBoot<'a> {
    pub device: &'a Profile,
    pub serial: Option<&'a str>,
    pub image: &'a Path,
    pub rollback: &'a Path,
    /// `boot` normally; `recovery` keeps Android's own boot image untouched
    pub partition: &'a str,
    pub min_battery: u8,
    pub dry_run: bool,
    pub yes: bool,
}

fn boot_image_id(path: &Path) -> Result<String> {
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    ensure!(
        data.starts_with(BOOT_MAGIC),
        "{} is not an Android boot image",
        path.display()
    );
    Ok(Sha1::digest(&data)
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// `fastboot` acts on whichever device it finds, so there must be only one. It lists a device a
/// moment after the USB id shows up, so an empty list is asked again for a while.
pub(crate) fn one_fastboot_device() -> Result<()> {
    let count = || -> Result<usize> {
        let out = run("fastboot", &["devices".into()])?;
        Ok(out.lines().filter(|l| l.contains("fastboot")).count())
    };
    let start = Instant::now();
    let mut found = count()?;
    while found == 0 && start.elapsed() < Duration::from_secs(10) {
        sleep(Duration::from_millis(500));
        found = count()?;
    }
    ensure!(
        found == 1,
        "{found} devices in fastboot: connect only the tablet"
    );
    Ok(())
}

fn wait_state(usb: &Usb, name: &str, timeout: Duration) -> Result<bool> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if current_states(usb)?.contains(name) {
            return Ok(true);
        }
        sleep(Duration::from_millis(300));
    }
    Ok(false)
}

/// Flashes `image` to the boot partition and waits until Android is up again. Every wait is on a
/// state that is checked (USB id, `fastboot getvar`, `sys.boot_completed`), never on a timer alone.
pub fn flash_boot(o: &FlashBoot) -> Result<()> {
    let (new_id, old_id) = (boot_image_id(o.image)?, boot_image_id(o.rollback)?);
    // on `recovery` the two may be one file: that is putting the stock image back, and a bad
    // recovery image never stops Android from booting
    ensure!(
        new_id != old_id || o.partition == "recovery",
        "image and rollback are the same file content; the rollback must be the stock image"
    );
    let state = adb(o.serial, &["get-state"])?;
    ensure!(
        state.trim() == "device",
        "adb state is {:?}, not `device`; see manual-steps.md",
        state.trim()
    );
    let level = battery_level(&adb(o.serial, &["shell", "dumpsys battery"])?)
        .context("no battery level in dumpsys battery")?;
    ensure!(
        level >= o.min_battery,
        "battery is {level}%, below {}%: charge first",
        o.min_battery
    );
    println!(
        "ready: flash {} ({new_id}) to {}, rollback {} ({old_id}), battery {level}%",
        o.image.display(),
        o.partition,
        o.rollback.display()
    );
    if o.dry_run {
        println!("dry run: nothing was changed");
        return Ok(());
    }
    ensure!(
        o.yes,
        "every flash needs the user's explicit yes in chat: pass --yes only after they gave it"
    );

    let start = Instant::now();
    adb(o.serial, &["reboot", "bootloader"])?;
    if !wait_state(&o.device.usb, "fastboot", Duration::from_secs(60))? {
        bail!(
            "no fastboot USB device after 60 s: {}, then rerun",
            o.device.fastboot_keys
        );
    }
    let product = (0..10).find_map(|_| {
        run("fastboot", &["getvar".into(), "product".into()])
            .ok()
            .filter(|t| t.contains("Android Fastboot"))
            .or_else(|| {
                sleep(Duration::from_secs(1));
                None
            })
    });
    ensure!(
        product.is_some(),
        "fastboot USB device present but `getvar product` does not answer: a hung bootloader (see manual-steps.md)"
    );
    println!("fastboot answers at +{:.0}s", start.elapsed().as_secs_f32());
    one_fastboot_device()?;

    run(
        "fastboot",
        &[
            "flash".into(),
            o.partition.into(),
            o.image.display().to_string(),
        ],
    )?;
    println!("flash reported OKAY");
    run("fastboot", &["continue".into()])?;
    if !wait_state(&o.device.usb, "android", Duration::from_secs(150))? {
        bail!(
            "Android did not appear on USB within 150 s: suspect a boot loop (see manual-steps.md). Roll back: fastboot flash {} {}",
            o.partition,
            o.rollback.display()
        );
    }
    println!("android on USB at +{:.0}s", start.elapsed().as_secs_f32());
    let booted = (0..60).any(|_| {
        let done =
            adb(o.serial, &["shell", "getprop sys.boot_completed"]).is_ok_and(|t| t.trim() == "1");
        if !done {
            sleep(Duration::from_secs(3));
        }
        done
    });
    ensure!(
        booted,
        "adb is up but sys.boot_completed never became 1; roll back: fastboot flash {} {}",
        o.partition,
        o.rollback.display()
    );
    println!(
        "booted at +{:.0}s. Rollback if needed: fastboot flash {} {}",
        start.elapsed().as_secs_f32(),
        o.partition,
        o.rollback.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dumpsys_output() {
        assert_eq!(
            wakefulness("Power Manager State:\n  mWakefulness=Dozing\n  mWakeLockSummary=0x0"),
            "Dozing"
        );
        assert_eq!(wakefulness("nothing here"), "unknown");
        assert_eq!(
            battery_level(
                "Current Battery Service state:\n  AC powered: false\n  level: 87\n  scale: 100"
            ),
            Some(87)
        );
        assert_eq!(battery_level("no level"), None);
    }

    #[test]
    fn serial_goes_first() {
        assert_eq!(
            adb_args(Some("abc"), &["get-state"]),
            ["-s", "abc", "get-state"]
        );
        assert_eq!(adb_args(None, &["get-state"]), ["get-state"]);
    }

    #[test]
    fn refuses_a_file_that_is_not_a_boot_image() {
        let dir = std::env::temp_dir().join("tablet-revive-test-notboot.img");
        std::fs::write(&dir, b"hello").unwrap();
        assert!(boot_image_id(&dir).is_err());
        std::fs::remove_file(&dir).unwrap();
    }
}

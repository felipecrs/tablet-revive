//! Commands that drive adb and fastboot (Android platform-tools must be on PATH): look at the
//! screen, and flash a boot image with every precondition checked and every wait on a real state.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use sha1::{Digest, Sha1};

use crate::current_states;
use crate::profile::{Profile, Usb};
use crate::shell::Shell;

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

/// The devices in `adb devices` that are on a cable: not `ip:port`, mDNS or an emulator.
fn usb_devices(devices: &str) -> impl Iterator<Item = &str> {
    devices
        .lines()
        .filter_map(|l| Some(l.split_once('\t')?.0))
        .filter(|s| !(s.contains(':') || s.contains("._adb") || s.starts_with("emulator-")))
}

fn only_usb(devices: &str) -> Result<String> {
    let mut usb = usb_devices(devices);
    match (usb.next(), usb.next()) {
        (Some(one), None) => Ok(one.to_string()),
        (None, _) => bail!("adb lists no USB device (network ones are ignored: pass --serial)"),
        (Some(a), Some(b)) => bail!("adb lists several USB devices ({a}, {b}): pass --serial"),
    }
}

/// The serial for `adb -s`: the given one, else `ANDROID_SERIAL`, else the only USB device.
pub(crate) fn usb_serial(given: Option<&str>) -> Result<String> {
    let from_env = || {
        std::env::var("ANDROID_SERIAL")
            .ok()
            .filter(|s| !s.is_empty())
    };
    match given.map(String::from).or_else(from_env) {
        Some(serial) => Ok(serial),
        None => only_usb(&adb(None, &["devices"])?),
    }
}

/// Waits until Android, on USB and in adb, says it has booted.
fn wait_booted(serial: Option<&str>, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    loop {
        let booted = usb_serial(serial).and_then(|s| {
            let answer = adb(Some(&s), &["shell", "getprop sys.boot_completed"])?;
            ensure!(answer.trim() == "1", "sys.boot_completed is not 1 yet");
            Ok(())
        });
        match booted {
            Ok(()) => return Ok(()),
            Err(e) if start.elapsed() >= timeout => {
                return Err(e.context("Android did not finish booting in time"));
            }
            Err(_) => sleep(Duration::from_secs(3)),
        }
    }
}

/// While the tablet is not in Android, a device in adb is another one, and would be asked in its
/// place.
fn no_stranger(states: &BTreeSet<String>, serial: Option<&str>) -> Result<()> {
    let named = serial.is_some() || std::env::var_os("ANDROID_SERIAL").is_some();
    if !named && !states.contains("android") {
        ensure!(
            usb_devices(&adb(None, &["devices"])?).next().is_none(),
            "another Android device is on USB: pass --serial"
        );
    }
    Ok(())
}

/// Brings the tablet back to Android from the test kernel or fastboot, and waits until it booted.
pub fn android(usb: &Usb, serial: Option<&str>) -> Result<()> {
    let states = current_states(usb)?;
    no_stranger(&states, serial)?;
    let mut no_shell = String::new();
    if states.contains("fastboot") {
        one_fastboot_device()?;
        run("fastboot", &["continue".into()])?;
    } else {
        match Shell::connect(None, Duration::ZERO) {
            // in the background, so that the shell answers before the tablet goes
            Ok(mut shell) => {
                let reboot = "(sync; sleep 1; reboot -f) >/dev/null 2>&1 &";
                let (out, status) = shell.run(reboot, Duration::from_secs(20))?;
                ensure!(status == 0, "could not reboot the test kernel: {out}");
            }
            // Android already, or on its way; why there is no shell matters if it never shows up
            Err(e) => no_shell = format!("; no test kernel shell either: {e:#}"),
        }
    }
    ensure!(
        wait_state(usb, "android", Duration::from_secs(180))?,
        "no Android on USB after 180 s{no_shell}"
    );
    wait_booted(serial, Duration::from_secs(120))?;
    println!("Android has booted");
    Ok(())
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
    /// the image holds a mainline kernel built with `boot --nand --fallback`: wait for
    /// its system to come up, not for Android
    pub mainline: bool,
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

/// Refuses a boot image whose kernel does not start with the stub of
/// `boot --nand --fallback`: only with that one does a system that fails to come up end in
/// fastboot, and not in itself again.
fn check_fallback_stub(image: &[u8], boot_flag: u32) -> Result<()> {
    // header v0: the page size is at 36, and the kernel starts at the second page
    let page = image
        .get(36..40)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let stub = page.and_then(|p| image.get(p..p.checked_add(1024)?));
    ensure!(
        stub.is_some_and(|s| s.chunks(4).any(|w| w == boot_flag.to_le_bytes())),
        "the image's kernel does not start with the fallback stub: build it with `boot --nand --fallback`"
    );
    Ok(())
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

/// Flashes `image` to the boot partition and waits until Android (or the mainline system) is up.
/// Every wait is on a state that is checked (USB id, `fastboot getvar`, `sys.boot_completed`, the
/// mainline system's shell), never on a timer alone.
pub fn flash_boot(o: &FlashBoot) -> Result<()> {
    // `fastboot continue` starts `boot`: elsewhere an older system would pass for the new image
    ensure!(
        !o.mainline || o.partition == "boot",
        "--mainline waits for what `boot` starts, so it cannot try a {} image",
        o.partition
    );
    let (new_id, old_id) = (boot_image_id(o.image)?, boot_image_id(o.rollback)?);
    // on `recovery` the two may be one file: that is putting the stock image back, and a bad
    // recovery image never stops Android from booting
    ensure!(
        new_id != old_id || o.partition == "recovery",
        "image and rollback are the same file content; the rollback must be the stock image"
    );
    if o.mainline {
        let image =
            std::fs::read(o.image).with_context(|| format!("reading {}", o.image.display()))?;
        check_fallback_stub(&image, o.device.soc()?.boot_flag)?;
    }
    // from Android, or from the mainline kernel or fastboot to put the stock image back
    let states = current_states(&o.device.usb)?;
    no_stranger(&states, o.serial)?;
    let serial = match states.contains("android") {
        true => Some(usb_serial(o.serial)?),
        false => None,
    }
    .filter(|s| adb(Some(s), &["get-state"]).is_ok_and(|state| state.trim() == "device"));
    let battery = match &serial {
        Some(s) => {
            let level = battery_level(&adb(Some(s), &["shell", "dumpsys battery"])?)
                .context("no battery level in dumpsys battery")?;
            ensure!(
                level >= o.min_battery,
                "battery is {level}%, below {}%: charge first",
                o.min_battery
            );
            format!("battery {level}%")
        }
        None => {
            ensure!(
                o.min_battery == 0,
                "Android does not answer adb, so the battery cannot be read: bring the tablet to \
                 Android first, or pass --min-battery 0"
            );
            "battery not read".into()
        }
    };
    println!(
        "ready: flash {} ({new_id}) to {}, rollback {} ({old_id}), {battery}",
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
    // a --serial that does not answer must not fall back to whatever other device is on USB
    let serial = serial.as_deref().or(o.serial);
    crate::ramboot::to_fastboot(o.device, serial)?;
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

    flash_and_continue(o.partition, o.image).with_context(|| by_hand(o))?;
    if o.mainline {
        return wait_mainline(o, serial, start);
    }
    wait_android(o, serial, start)?;
    Ok(())
}

fn flash_and_continue(partition: &str, image: &Path) -> Result<()> {
    run(
        "fastboot",
        &[
            "flash".into(),
            partition.into(),
            image.display().to_string(),
        ],
    )?;
    println!("flash reported OKAY");
    run("fastboot", &["continue".into()])?;
    Ok(())
}

/// What to do when the tool cannot put the rollback image back itself.
fn by_hand(o: &FlashBoot) -> String {
    format!(
        "do not reboot it from the bootloader: fastboot flash {} {}",
        o.partition,
        o.rollback.display()
    )
}

/// Waits for the flashed mainline system to come up: its shell answers and it has cleared the
/// bootloader's flag. One that does not get there ends in fastboot, and the rollback image goes back.
fn wait_mainline(o: &FlashBoot, serial: Option<&str>, start: Instant) -> Result<()> {
    let cleared = format!(
        // the whole word: an empty answer is not a cleared flag
        "[ \"$(devmem {:#x} 32)\" = 0x00000000 ]",
        o.device.soc()?.boot_flag
    );
    // fastboot stays listed for a moment after `continue`; one that never leaves is rolled back too
    let gone = Instant::now();
    while current_states(&o.device.usb)?.contains("fastboot")
        && gone.elapsed() < Duration::from_secs(20)
    {
        sleep(Duration::from_millis(300));
    }
    while start.elapsed() < Duration::from_secs(420) {
        let up = Shell::net(Duration::ZERO).is_ok_and(|mut shell| {
            shell
                .run(&cleared, Duration::from_secs(10))
                .is_ok_and(|(_, status)| status == 0)
        });
        if up {
            println!(
                "mainline is up at +{:.0}s. It stays in {} until: tablet-revive flash-boot {} --rollback {} --min-battery 0",
                start.elapsed().as_secs_f32(),
                o.partition,
                o.rollback.display(),
                o.image.display()
            );
            return Ok(());
        }
        if current_states(&o.device.usb)?.contains("fastboot") {
            println!("the tablet is in fastboot: putting the rollback image back");
            one_fastboot_device()?;
            flash_and_continue(o.partition, o.rollback).with_context(|| by_hand(o))?;
            wait_android(o, serial, start)?;
            bail!(
                "the image did not come up; {} holds the rollback image again",
                o.partition
            );
        }
        sleep(Duration::from_millis(500));
    }
    bail!(
        "neither a mainline system nor fastboot after 420 s. If the tablet is up and this PC has no \
         172.16.42.x address, fix that and run flash-boot with the rollback image. When it shows \
         fastboot: fastboot flash {} {}",
        o.partition,
        o.rollback.display()
    )
}

fn wait_android(o: &FlashBoot, serial: Option<&str>, start: Instant) -> Result<()> {
    if !wait_state(&o.device.usb, "android", Duration::from_secs(150))? {
        bail!(
            "Android did not appear on USB within 150 s: suspect a boot loop (see manual-steps.md). Roll back: fastboot flash {} {}",
            o.partition,
            o.rollback.display()
        );
    }
    println!("android on USB at +{:.0}s", start.elapsed().as_secs_f32());
    wait_booted(serial, Duration::from_secs(180)).with_context(|| {
        format!(
            "roll back: fastboot flash {} {}",
            o.partition,
            o.rollback.display()
        )
    })?;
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
    fn only_the_fallback_stub_passes() {
        let flag = 0x0700_0118_u32;
        let mut image = vec![0; 2 * 2048];
        image[36..40].copy_from_slice(&2048_u32.to_le_bytes());
        assert!(check_fallback_stub(&image, flag).is_err());
        image[2048 + 1020..2048 + 1024].copy_from_slice(&flag.to_le_bytes());
        assert!(check_fallback_stub(&image, flag).is_ok());
        assert!(check_fallback_stub(&image[..2048], flag).is_err());
    }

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
    fn only_a_single_cable_device_is_picked_by_itself() {
        let tv = "List of devices attached\n192.168.1.9:5555\tdevice\nemulator-5554\tdevice\n";
        let tablet = format!("{tv}0123456789\tdevice\nadb-X-y._adb-tls-connect._tcp\tdevice\n");
        assert_eq!(only_usb(&tablet).unwrap(), "0123456789");
        assert!(only_usb(tv).is_err());
        assert_eq!(usb_devices(tv).next(), None);
        assert!(only_usb(&format!("{tablet}9876543210\tdevice\n")).is_err());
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

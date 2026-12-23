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

/// Brings the tablet back to Android from the test kernel or fastboot, and waits until it booted.
pub fn android(usb: &Usb, serial: Option<&str>) -> Result<()> {
    let states = current_states(usb)?;
    // while the tablet is away, a device in adb is another one, and it would be asked in its place
    let named = serial.is_some() || std::env::var_os("ANDROID_SERIAL").is_some();
    if !named && !states.contains("android") {
        ensure!(
            usb_devices(&adb(None, &["devices"])?).next().is_none(),
            "another Android device is on USB: pass --serial"
        );
    }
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

#[derive(Clone, Copy)]
pub struct FlashBoot<'a> {
    pub device: &'a Profile,
    pub serial: Option<&'a str>,
    pub image: &'a Path,
    pub rollback: &'a Path,
    /// `boot` normally; `recovery` keeps Android's own boot image untouched
    pub partition: &'a str,
    /// An image for `system`, flashed with a `boot` that needs it
    pub system: Option<&'a Path>,
    /// The data partition, to erase it
    pub erase: Option<&'a str>,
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
    ensure!(
        o.partition == "boot" || (o.system.is_none() && o.erase.is_none()),
        "--system and --erase go with the boot partition"
    );
    if let Some(system) = o.system {
        ensure!(system.is_file(), "no file {}", system.display());
    }
    let state = adb(o.serial, &["get-state"])?;
    ensure!(
        state.trim() == "device",
        "adb state is {:?}, not `device`; see manual-steps.md",
        state.trim()
    );
    let battery = adb(o.serial, &["shell", "dumpsys battery"])?;
    let level = battery_level(&battery)
        .with_context(|| format!("no battery level in dumpsys battery: {battery:?}"))?;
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
    if let Some(system) = o.system {
        println!("also: flash {} to system", system.display());
    }
    if let Some(data) = o.erase {
        println!("also: erase {data}, which deletes every app and its data");
    }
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

    if let Some(system) = o.system {
        let system = system.display().to_string();
        run("fastboot", &["flash".into(), "system".into(), system])
            .context("system may be half written: flash it again before anything else")?;
        println!("system flashed at +{:.0}s", start.elapsed().as_secs_f32());
    }
    run(
        "fastboot",
        &[
            "flash".into(),
            o.partition.into(),
            o.image.display().to_string(),
        ],
    )?;
    println!("flash reported OKAY");
    if let Some(data) = o.erase {
        run("fastboot", &["erase".into(), data.into()])?;
        println!("{data} erased");
    }
    run("fastboot", &["continue".into()])?;
    if !wait_state(&o.device.usb, "android", Duration::from_secs(150))? {
        bail!(
            "Android did not appear on USB within 150 s: suspect a boot loop (see manual-steps.md). Roll back: fastboot flash {} {}",
            o.partition,
            o.rollback.display()
        );
    }
    println!("android on USB at +{:.0}s", start.elapsed().as_secs_f32());
    // a first boot takes minutes, and adb waits for someone to allow this computer again
    let mut wait = Duration::from_secs(180);
    if o.erase.is_some() {
        wait = Duration::from_secs(900);
        println!("first boot: allow USB debugging on the tablet when it asks");
    }
    wait_booted(o.serial, wait).with_context(|| {
        format!(
            "roll back: fastboot flash {} {}",
            o.partition,
            o.rollback.display()
        )
    })?;
    verify_flash(o.serial, o.partition, o.image)?;
    println!(
        "booted at +{:.0}s. Rollback if needed: fastboot flash {} {}",
        start.elapsed().as_secs_f32(),
        o.partition,
        o.rollback.display()
    );
    Ok(())
}

/// Reads the partition back and compares it with the file. Where that can't be done, says so.
fn verify_flash(serial: Option<&str>, partition: &str, image: &Path) -> Result<()> {
    let data = std::fs::read(image).with_context(|| format!("reading {}", image.display()))?;
    let node = format!("/dev/block/by-name/{partition}");
    let read = format!(
        "su 0 sh -c 'test -e {node} && head -c {} {node} | sha1sum'",
        data.len()
    );
    let want: String = Sha1::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    // adb has dropped for a few seconds just after a boot: one more try
    let got = adb(serial, &["shell", &read]).or_else(|_| {
        sleep(Duration::from_secs(5));
        wait_booted(serial, Duration::from_secs(60))?;
        adb(serial, &["shell", &read])
    });
    match got {
        Ok(got) => {
            ensure!(
                got.split_whitespace().next() == Some(&want),
                "the {partition} partition does not hold {}: flash it again",
                image.display()
            );
            println!("{partition} read back: it holds the image");
        }
        Err(_) => println!("{partition} not read back (needs root and {node})"),
    }
    Ok(())
}

/// `/data/local/tmp/<prefix><folder name>` for a host folder, in a shell command: nothing that a
/// shell would read as more than a name.
pub(crate) fn tablet_dir(dir: &Path, prefix: &str) -> Result<String> {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .context("the folder needs a name")?;
    ensure!(
        name.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)),
        "rename {name:?}: letters, digits, '-', '_' and '.' only"
    );
    Ok(format!("/data/local/tmp/{prefix}{name}"))
}

/// Copies a file into a folder on the tablet, unless it is there already with the same size and
/// time (`adb push` keeps the time).
pub(crate) fn push_new(serial: Option<&str>, file: &Path, to: &str) -> Result<()> {
    let name = file.file_name().context("a file")?.to_string_lossy();
    let meta = std::fs::metadata(file).with_context(|| format!("reading {}", file.display()))?;
    let time = meta.modified()?.duration_since(std::time::UNIX_EPOCH)?;
    let there = adb(
        serial,
        &["shell", &format!("stat -c '%s %Y' '{to}/{name}'")],
    );
    if there.is_ok_and(|s| s.trim() == format!("{} {}", meta.len(), time.as_secs())) {
        return Ok(());
    }
    println!("copying {name} ({} MB)", meta.len() / 1_000_000);
    push(serial, file, to)?;
    // on slow flash Android stalls while a big file is written back, and dumpsys then times out
    adb(serial, &["shell", "sync"])?;
    Ok(())
}

pub(crate) fn push(serial: Option<&str>, file: &Path, to: &str) -> Result<()> {
    let file = file.to_str().context("a path adb can read")?;
    adb(serial, &["push", file, &format!("{to}/")])?;
    Ok(())
}

pub struct TryRecovery<'a> {
    /// The file on the tablet the test image writes
    pub result: &'a str,
    /// A folder to copy to `/data/local/tmp/<its name>` before anything is flashed
    pub files: Option<&'a Path>,
    /// A folder here to copy the result file's folder into, once the installed Android is back
    pub pull: Option<&'a Path>,
    /// How long the test may take until the installed Android is back
    pub wait: Duration,
}

/// Flashes a test image to `recovery`, boots it once, reads the file it left behind, and puts the
/// stock image back. The test image reboots by itself and writes the result where the installed
/// Android can see it.
pub fn try_recovery(o: &FlashBoot, t: &TryRecovery) -> Result<()> {
    let result = t.result;
    let files = t
        .files
        .map(|d| Ok::<_, anyhow::Error>((d, tablet_dir(d, "")?)));
    let files = files.transpose()?;
    if !o.dry_run {
        adb(o.serial, &["shell", "su 0 true"]).context("reading the result needs root (su)")?;
        if let Some((dir, to)) = &files {
            adb(o.serial, &["shell", &format!("mkdir -p {to}")])?;
            for entry in std::fs::read_dir(dir).with_context(|| format!("{}", dir.display()))? {
                push_new(o.serial, &entry?.path(), to)?;
            }
        }
    }
    flash_boot(o)?;
    if o.dry_run {
        println!("dry run: would then boot recovery, read {result} and flash the rollback image");
        return Ok(());
    }
    // adb has dropped for a few seconds just after a boot: wait it out before each next step
    let ran = wait_booted(o.serial, Duration::from_secs(180)).and_then(|()| boot_recovery(o, t));
    // said now, or a failing rollback would hide it
    if let Err(e) = &ran {
        println!("the test failed: {e:#}");
    }
    // if this gives up, the rollback says what is wrong
    let _ = wait_booted(o.serial, Duration::from_secs(60));
    flash_boot(&FlashBoot {
        image: o.rollback,
        rollback: o.image,
        ..*o
    })
    .with_context(|| {
        format!(
            "the test image is still on recovery: fastboot flash recovery {}",
            o.rollback.display()
        )
    })?;
    print!("{}", ran?);
    Ok(())
}

/// Copies the folder of `file` on the tablet into `to`. It goes through a copy that `adb` can read,
/// since what a test image writes has no SELinux label.
fn pull_folder(serial: Option<&str>, file: &str, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("making {}", to.display()))?;
    adb(serial, &["shell", &copy_for_pull(file)?])?;
    let to = to.to_str().context("a path adb can read")?;
    adb(serial, &["pull", &format!("{PULL_COPY}/."), to])?;
    adb(serial, &["shell", &format!("su 0 rm -rf {PULL_COPY}")])?;
    Ok(())
}

const PULL_COPY: &str = "/data/local/tmp/tablet-revive-pull";

fn copy_for_pull(file: &str) -> Result<String> {
    let folder = file.rsplit_once('/').map(|(folder, _)| folder);
    let folder = folder.filter(|f| {
        !f.is_empty()
            && f.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
    });
    let folder = folder.with_context(|| format!("{file:?}: no folder that can be copied"))?;
    Ok(format!(
        "su 0 sh -c 'rm -rf {PULL_COPY} && cp -r {folder} {PULL_COPY} && \
         chcon -R u:object_r:shell_data_file:s0 {PULL_COPY} && chmod -R a+rX {PULL_COPY}'"
    ))
}

/// Whether `getprop sys.boot_completed; getprop ro.build.fingerprint` describes a booted `system`.
fn booted_as(answer: &str, system: &str) -> bool {
    answer.lines().map(str::trim).eq(["1", system])
}

fn boot_recovery(o: &FlashBoot, t: &TryRecovery) -> Result<String> {
    let result = t.result;
    // the test may boot another Android that shows up in adb too: wait for this one
    let system = adb(o.serial, &["shell", "getprop ro.build.fingerprint"])?;
    let system = system.trim();
    // an older run's file must not pass for this one's
    adb(o.serial, &["shell", &format!("su 0 rm -f '{result}'")])?;
    adb(o.serial, &["reboot", "recovery"])?;
    println!("booting recovery");
    let start = Instant::now();
    // Android stays on USB for a moment after the command
    while current_states(&o.device.usb)?.contains("android") {
        ensure!(
            start.elapsed() < Duration::from_secs(60),
            "the tablet did not leave Android"
        );
        sleep(Duration::from_millis(300));
    }
    let state = "getprop sys.boot_completed; getprop ro.build.fingerprint";
    while !adb(o.serial, &["shell", state]).is_ok_and(|a| booted_as(&a, system)) {
        ensure!(
            start.elapsed() < t.wait,
            "Android is not back {} s after booting recovery: {}, then fastboot flash recovery {}",
            t.wait.as_secs(),
            o.device.fastboot_keys,
            o.rollback.display()
        );
        sleep(Duration::from_secs(3));
    }
    println!("Android is back at +{:.0}s", start.elapsed().as_secs_f32());
    if let Some(to) = t.pull {
        // also when there is no result: the other files may say why
        pull_folder(o.serial, result, to)?;
    }
    adb(o.serial, &["shell", &format!("su 0 cat '{result}'")])
        .with_context(|| format!("no {result}: the image did not get as far as writing it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_only_a_plain_folder_for_pull() {
        let copy = copy_for_pull("/data/local/tmp/boot-android/out/result.txt").unwrap();
        assert!(copy.contains("cp -r /data/local/tmp/boot-android/out /data"));
        for bad in [
            "result.txt",
            "/result.txt",
            "/a b/result.txt",
            "/a';x/result.txt",
        ] {
            assert!(copy_for_pull(bad).is_err(), "{bad}");
        }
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
    fn only_plain_folder_names_reach_the_tablets_shell() {
        assert_eq!(
            tablet_dir(Path::new("x/sandbox-a12"), "userspace-").unwrap(),
            "/data/local/tmp/userspace-sandbox-a12"
        );
        assert!(tablet_dir(Path::new("x/a;reboot"), "").is_err());
        assert!(tablet_dir(Path::new("x/two words"), "").is_err());
        assert!(tablet_dir(Path::new(".."), "").is_err());
    }

    #[test]
    fn waits_for_the_installed_android_only() {
        assert!(booted_as("1\r\nphh/lineage\r\n", "phh/lineage"));
        assert!(!booted_as("1\nphh/newer\n", "phh/lineage"));
        assert!(!booted_as("\nphh/lineage\n", "phh/lineage"));
    }

    #[test]
    fn refuses_a_file_that_is_not_a_boot_image() {
        let dir = std::env::temp_dir().join("tablet-revive-test-notboot.img");
        std::fs::write(&dir, b"hello").unwrap();
        assert!(boot_image_id(&dir).is_err());
        std::fs::remove_file(&dir).unwrap();
    }
}

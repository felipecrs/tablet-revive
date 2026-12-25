//! Boot a test kernel from RAM with the stock bootloader's `fastboot boot`: nothing is written to
//! the tablet. u-boot runs `bootm` only on a `uImage` (anything else it jumps into blindly), so the
//! kernel is wrapped in one first.

use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};

use crate::current_states;
use crate::kexec::arm;
use crate::profile::{Profile, Usb};
use crate::shell::Shell;

/// A legacy u-boot image: a 64-byte big-endian header and the kernel.
fn uimage(data: &[u8], load: u32, time: u32) -> Vec<u8> {
    let mut header = [0u8; 64];
    let mut put = |at: usize, value: u32| header[at..at + 4].copy_from_slice(&value.to_be_bytes());
    put(0, 0x2705_1956);
    put(8, time);
    put(12, data.len() as u32);
    put(16, load);
    put(20, load);
    put(24, crc32fast::hash(data));
    header[28..32].copy_from_slice(&[5, 2, 2, 0]); // Linux, ARM, kernel, not compressed
    header[32..45].copy_from_slice(b"tablet-revive"); // the image's name
    let crc = crc32fast::hash(&header);
    header[4..8].copy_from_slice(&crc.to_be_bytes());
    [&header[..], data].concat()
}

fn wait_for_fastboot(usb: &Usb, keys: &str, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    while !current_states(usb)?.contains("fastboot") {
        ensure!(
            start.elapsed() < timeout,
            "no fastboot device after {} s: {keys}",
            timeout.as_secs()
        );
        sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Gets the tablet into its bootloader's fastboot mode from wherever it is: already there, in the
/// test kernel (set the flag and let its deadline reset it, which works even when a reboot would
/// hang) or in Android.
pub fn to_fastboot(device: &Profile, serial: Option<&str>) -> Result<()> {
    let (soc, mailbox) = (device.soc()?, device.mainline()?.mailbox);
    let states = current_states(&device.usb)?;
    if states.contains("fastboot") {
        return Ok(());
    }
    // while Android is on USB, a shell that answers is some other device's
    let shell = match states.contains("android") {
        true => None,
        false => Shell::connect(None, Duration::ZERO).ok(),
    };
    if let Some(mut shell) = shell {
        let script = format!(
            "devmem {:#x} 32 {:#x} && {}",
            soc.boot_flag,
            soc.fastboot_flag,
            arm(mailbox, 2)
        );
        let (out, status) = shell.run(&script, Duration::from_secs(10))?;
        ensure!(status == 0, "could not ask the test kernel to reset: {out}");
    } else {
        crate::device::usb_serial(serial)
            .and_then(|s| crate::device::adb(Some(&s), &["reboot", "bootloader"]))
            .context("neither the test kernel nor Android answers")?;
    }
    wait_for_fastboot(&device.usb, &device.fastboot_keys, Duration::from_secs(60))
}

/// Wraps `kernel` and starts it from RAM at `load`. The tablet must be in fastboot.
pub fn boot(kernel: &Path, load: u32) -> Result<()> {
    crate::device::one_fastboot_device()?;
    let data = std::fs::read(kernel).with_context(|| format!("reading {}", kernel.display()))?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as u32);
    let image = std::env::temp_dir().join("tablet-revive-uImage");
    std::fs::write(&image, uimage(&data, load, time))?;
    let out = Command::new("fastboot")
        .arg("boot")
        .arg(&image)
        .output()
        .context("running fastboot: is Android platform-tools on PATH?")?;
    let text = String::from_utf8_lossy(&out.stderr);
    // the bootloader drops USB as it jumps, so "Booting" may end in a read error: the data
    // arriving is what counts, and the shell that follows is the proof. A refusal from the
    // bootloader itself reads "FAILED (remote".
    if !text.contains("Sending") || !text.contains("OKAY") || text.contains("FAILED (remote") {
        bail!("fastboot boot failed: {}", text.trim());
    }
    let _ = std::fs::remove_file(&image);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_carries_both_checksums() {
        const LOAD: u32 = 0x4000_8000;
        let img = uimage(b"kernel", LOAD, 7);
        let word = |at: usize| u32::from_be_bytes(img[at..at + 4].try_into().unwrap());
        assert_eq!(word(0), 0x2705_1956);
        assert_eq!((word(12), word(16), word(20)), (6, LOAD, LOAD));
        assert_eq!(word(24), crc32fast::hash(b"kernel"));
        let mut header = img[..64].to_vec();
        header[4..8].fill(0);
        assert_eq!(word(4), crc32fast::hash(&header));
        assert_eq!(&img[64..], b"kernel");
    }
}

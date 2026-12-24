//! Start another test kernel on the running one, over the USB network: no flash, no Android boot.
//! Before the jump it shortens the test loop's deadline, so a kernel that hangs resets the tablet
//! back to Android instead of sitting there for the rest of the session. An early hang is caught by
//! the watchdog, which the old kernel arms again for the new one.

use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use crate::shell::Shell;
use crate::timing::{self, step};

/// Written to the deadline's mailbox (`stub/start.S`, `patches/test/`) after the seconds at +4:
/// "DEAD".
const DEAD: u32 = 0x4441_4544;

pub struct Kexec<'a> {
    pub zimage: &'a Path,
    pub dtb: &'a Path,
    /// Seconds the new kernel has to bring its network up before the tablet resets
    pub safety: u64,
    /// Seconds the session lasts once the new kernel answers
    pub session: u64,
    /// The start stub's mailbox and the card system's marker file, from the device file
    pub mailbox: u32,
    pub root_marker: &'a str,
}

pub(crate) fn arm(mailbox: u32, seconds: u64) -> String {
    format!(
        "devmem {:#x} 32 {seconds} && devmem {mailbox:#x} 32 {DEAD:#x}",
        mailbox + 4
    )
}

pub(crate) fn check(shell: &mut Shell, script: &str) -> Result<String> {
    let (out, status) = shell.run(script, Duration::from_secs(60))?;
    ensure!(status == 0, "{script}: exit {status}\n{out}");
    Ok(out)
}

const BOOT_ID: &str = "cat /proc/sys/kernel/random/boot_id";

pub fn run(k: &Kexec) -> Result<()> {
    let read = |p: &Path| std::fs::read(p).with_context(|| format!("reading {}", p.display()));
    let (kernel, dtb) = (read(k.zimage)?, read(k.dtb)?);
    let start = Instant::now();
    let mut shell = Shell::net(Duration::from_secs(10))?;
    step("copy the kernel", || {
        shell.push(&kernel, "/dev/zImage")?;
        shell.push(&dtb, "/dev/board.dtb")
    })?;
    check(
        &mut shell,
        "kexec -l /dev/zImage --dtb=/dev/board.dtb --command-line=\"$(cat /proc/cmdline)\"",
    )?;
    check(&mut shell, &arm(k.mailbox, k.safety))?;
    // every boot has its own id, so it tells a new kernel from the old one
    let before = check(&mut shell, BOOT_ID)?;
    check(&mut shell, "sync; (sleep 1; kexec -e) >/dev/null 2>&1 &")?;
    drop(shell);
    println!("jumping into the new kernel...");
    let mut shell = step("jump and boot", || {
        sleep(Duration::from_secs(4));
        Shell::net(Duration::from_secs(k.safety.saturating_sub(4).max(1)))
            .context("the new kernel did not come up; the tablet now resets to Android")
    })?;
    ensure!(
        check(&mut shell, BOOT_ID)? != before,
        "the old kernel is still running: kexec did not jump"
    );
    // a system on the SD card armed its own day-long deadline: leave it
    let test = format!("test -f {}", k.root_marker);
    let (_, card) = shell.run(&test, Duration::from_secs(20))?;
    let session = if card == 0 {
        "the card system's own".into()
    } else {
        check(&mut shell, &arm(k.mailbox, k.session))?;
        format!("{} s", k.session)
    };
    let release = check(&mut shell, "uname -r")?;
    println!(
        "new kernel {} is up, {} after the start; session: {session}",
        release.trim(),
        timing::human(start.elapsed())
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arms_the_mailbox_seconds_first_then_the_magic() {
        assert_eq!(
            arm(0x7fff_ff00, 90),
            "devmem 0x7fffff04 32 90 && devmem 0x7fffff00 32 0x44414544"
        );
        // the magic spells DEAD in the tablet's little-endian memory
        assert_eq!(&DEAD.to_le_bytes(), b"DEAD");
    }
}

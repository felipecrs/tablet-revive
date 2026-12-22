//! Start another test kernel on the running one, over the USB network: no flash, no Android boot.
//! Before the jump it shortens the CPU1 watcher's deadline, so a kernel that hangs resets the tablet
//! back to Android instead of sitting there for the rest of the session.

use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use crate::shell::Shell;
use crate::timing::{self, step};

/// The watcher's mailbox (`stub/start.S`): seconds from now at +4, then "DEAD" at +0.
const MAILBOX: u32 = 0x7fff_ff00;
const DEAD: u32 = 0x4441_4544;

pub struct Kexec<'a> {
    pub zimage: &'a Path,
    pub dtb: &'a Path,
    /// Seconds the new kernel has to bring its network up before the tablet resets
    pub safety: u64,
    /// Seconds the session lasts once the new kernel answers
    pub session: u64,
}

pub(crate) fn arm(seconds: u64) -> String {
    format!(
        "devmem {:#x} 32 {seconds} && devmem {MAILBOX:#x} 32 {DEAD:#x}",
        MAILBOX + 4
    )
}

fn check(shell: &mut Shell, script: &str) -> Result<String> {
    let (out, status) = shell.run(script, Duration::from_secs(60))?;
    ensure!(status == 0, "{script}: exit {status}\n{out}");
    Ok(out)
}

/// Seconds since boot, from `/proc/uptime`.
fn uptime(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok()
}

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
    check(&mut shell, &arm(k.safety))?;
    let before = uptime(&check(&mut shell, "cat /proc/uptime")?).context("no uptime")?;
    check(&mut shell, "sync; (sleep 1; kexec -e) >/dev/null 2>&1 &")?;
    drop(shell);
    println!("jumping into the new kernel...");
    let mut shell = step("jump and boot", || {
        sleep(Duration::from_secs(4));
        Shell::net(Duration::from_secs(k.safety.saturating_sub(4).max(1)))
            .context("the new kernel did not come up; the watcher now resets the tablet to Android")
    })?;
    let after = uptime(&check(&mut shell, "cat /proc/uptime")?).context("no uptime")?;
    ensure!(
        after < before,
        "the old kernel is still running: kexec did not jump"
    );
    // a system on the SD card armed its own day-long deadline: leave it
    let (_, card) = shell.run("test -f /etc/a50-root", Duration::from_secs(20))?;
    let session = if card == 0 {
        "the card system's own".into()
    } else {
        check(&mut shell, &arm(k.session))?;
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
            arm(90),
            "devmem 0x7fffff04 32 90 && devmem 0x7fffff00 32 0x44414544"
        );
        // the magic spells DEAD in the tablet's little-endian memory
        assert_eq!(&DEAD.to_le_bytes(), b"DEAD");
    }

    #[test]
    fn reads_uptime() {
        assert_eq!(uptime("12.50 40.00\n"), Some(12.5));
        assert_eq!(uptime(""), None);
    }
}

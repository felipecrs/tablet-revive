//! A system in RAM: the root filesystem of a card image, copied into compressed RAM (zram) on the
//! test kernel, which then switches to it. Nothing is written to the tablet's storage, and nothing
//! is kept.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::shell::Shell;

/// Where `cheip/pmos.sh` puts the root filesystem in its card image: partition 1, to the end.
const ROOT_AT: usize = 1 << 20;

/// Runs `script` on the tablet and returns its output; its failure is an error.
fn must(shell: &mut Shell, script: &str) -> Result<String> {
    let (out, status) = shell.run(script, Duration::from_secs(30))?;
    ensure!(status == 0, "failed on the tablet: {script}\n{out}");
    Ok(out)
}

/// Copies the image's root into RAM on the test kernel, switches to it and waits for its shell.
/// `marker` is the file that tells the test kernel's init the filesystem is a system.
pub fn start(mut shell: Shell, image: &[u8], marker: &str) -> Result<()> {
    let root = image
        .get(ROOT_AT..)
        .context("the system image is too short")?;
    // a new device: Cheip makes zram0 its swap, and would format whatever is on it
    let n = must(
        &mut shell,
        &format!(
            "n=$(cat /sys/class/zram-control/hot_add) && echo zstd >/sys/block/zram$n/comp_algorithm && \
             echo {} >/sys/block/zram$n/disksize && echo $n",
            root.len()
        ),
    )?;
    let device = format!("/dev/zram{}", n.trim());
    shell.write_block(root, &device)?;
    // the init switches once /switch is there, and ends this shell: after the reply
    must(
        &mut shell,
        &format!(
            "mkdir -p /newroot && mount -t ext4 -o noatime,discard {device} /newroot && \
             test -f /newroot{marker} && {{ (sleep 2; touch /switch) >/dev/null 2>&1 & }}"
        ),
    )?;
    drop(shell);
    // long enough for the init to have ended the old shell
    sleep(Duration::from_secs(8));
    let mut shell = Shell::net(Duration::from_secs(240))?;
    must(&mut shell, "grep -q '^/dev/zram[0-9]* / ' /proc/mounts")?;
    Ok(())
}

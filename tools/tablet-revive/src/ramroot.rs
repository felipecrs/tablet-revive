//! A system in RAM: the root filesystem of a card image, copied into compressed RAM (zram) on the
//! test kernel, which then switches to it. Nothing is written to the tablet's storage, and nothing
//! is kept.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::shell::Shell;

/// The first partition of a disk image with an MBR, as `cheip/build.sh` makes it.
fn first_partition(image: &[u8]) -> Result<&[u8]> {
    ensure!(
        image.get(510..512) == Some(&[0x55, 0xaa]),
        "the image has no partition table"
    );
    // the first entry is at byte 446, with its first sector at +8 and its sector count at +12
    let bytes = |at| {
        let sectors = u32::from_le_bytes([image[at], image[at + 1], image[at + 2], image[at + 3]]);
        sectors as usize * 512
    };
    let (start, len): (usize, usize) = (bytes(454), bytes(458));
    image
        .get(start..start.saturating_add(len))
        .filter(|partition| !partition.is_empty())
        .context("the image ends before its first partition does")
}

/// Runs `script` on the tablet and returns its output; its failure is an error.
fn must(shell: &mut Shell, script: &str) -> Result<String> {
    let (out, status) = shell.run(script, Duration::from_secs(30))?;
    ensure!(status == 0, "failed on the tablet: {script}\n{out}");
    Ok(out)
}

/// Copies the image's root into RAM on the test kernel, switches to it and waits for its shell.
/// `marker` is the file that tells the test kernel's init the filesystem is a system.
pub fn start(mut shell: Shell, image: &[u8], marker: &str) -> Result<()> {
    let root = first_partition(image)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_first_partition() {
        let mut image = vec![0; 4 * 512];
        image[510] = 0x55;
        image[511] = 0xaa;
        image[454] = 2; // from sector 2
        image[458] = 1; // one sector
        image[2 * 512] = 7;
        let partition = first_partition(&image).unwrap();
        assert_eq!((partition.len(), partition[0]), (512, 7));
        image[458] = 3; // past the end
        assert!(first_partition(&image).is_err());
        assert!(first_partition(&[0; 100]).is_err());
    }
}

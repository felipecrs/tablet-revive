//! A picture that shows what is wrong with a new display driver: swapped colours (the bars are red,
//! green, blue, white from the left), a shifted or cut picture (a magenta line on all four edges, unlike anything next to it) and
//! missing bits (a smooth black to white ramp below).

use std::time::Duration;

use anyhow::{Result, bail, ensure};

use crate::shell::Shell;

/// XRGB8888, little-endian in memory.
fn picture(width: usize, height: usize, stride: usize) -> Vec<u8> {
    let mut out = vec![0u8; stride * height];
    for y in 0..height {
        for x in 0..width {
            let rgb: u32 = if x == 0 || y == 0 || x == width - 1 || y == height - 1 {
                0x00ff_00ff
            } else if y < height * 2 / 3 {
                [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0x00ff_ffff][x * 4 / width]
            } else {
                (x * 255 / (width - 1)) as u32 * 0x0001_0101
            };
            out[y * stride + x * 4..][..4].copy_from_slice(&rgb.to_le_bytes());
        }
    }
    out
}

/// Draws the picture on the test kernel's first framebuffer. `cycle` leaves a job on the tablet
/// that turns the screen bright, dim and off in turns, so someone can look at any time; drawing
/// again without it stops the job.
pub fn run(cycle: bool) -> Result<()> {
    let mut shell = Shell::net(Duration::from_secs(10))?;
    let wait = Duration::from_secs(20);
    let (out, _) = shell.run(
        "cd /sys/class/graphics/fb0 && cat virtual_size stride bits_per_pixel",
        wait,
    )?;
    let numbers: Vec<usize> = out
        .split([',', '\n'])
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let [width, height, stride, 32] = numbers[..] else {
        bail!("no 32-bit framebuffer: {out}");
    };
    shell.push(&picture(width, height, stride), "/dev/pattern.raw")?;
    // the console would draw over it: stop its messages and the blinking cursor
    let (out, status) = shell.run(
        "[ -f /dev/pattern.pid ] && kill $(cat /dev/pattern.pid); rm -f /dev/pattern.pid\n\
         dmesg -n 1; echo 0 >/sys/class/graphics/fbcon/cursor_blink\n\
         echo 0 >/sys/class/graphics/fb0/blank; cat /dev/pattern.raw >/dev/fb0",
        wait,
    )?;
    ensure!(status == 0, "could not draw: {out}");
    if cycle {
        let (out, status) = shell.run(
            "b=$(echo /sys/class/backlight/*/brightness); was=$(cat $b)\n\
             (while :; do echo 255 >$b; sleep 4; echo 8 >$b; sleep 4; echo $was >$b\n\
             echo 1 >/sys/class/graphics/fb0/blank; sleep 4; echo 0 >/sys/class/graphics/fb0/blank\n\
             sleep 1; cat /dev/pattern.raw >/dev/fb0; done) </dev/null >/dev/null 2>&1 &\n\
             echo $! >/dev/pattern.pid",
            wait,
        )?;
        ensure!(status == 0, "could not start the cycle: {out}");
    }
    println!(
        "from the left: red, green, blue, white; a grey ramp below; a magenta line on every edge"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_frame_bars_and_ramp() {
        let (w, h, stride) = (16, 9, 68);
        let img = picture(w, h, stride);
        let at = |x: usize, y: usize| {
            u32::from_le_bytes(img[y * stride + x * 4..][..4].try_into().unwrap())
        };
        assert_eq!(img.len(), stride * h);
        assert_eq!(
            (at(0, 4), at(w - 1, 4), at(3, 0), at(3, h - 1)),
            (0x00ff_00ff, 0x00ff_00ff, 0x00ff_00ff, 0x00ff_00ff)
        );
        assert_eq!(
            (at(1, 1), at(4, 1), at(8, 1), at(12, 1)),
            (0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0x00ff_ffff)
        );
        assert_eq!((at(1, 7), at(14, 7)), (0x0011_1111, 0x00ee_eeee));
    }
}

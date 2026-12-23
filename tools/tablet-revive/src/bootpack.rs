//! Build a boot image (header v0, the format Allwinner tablets use) from a stock one: either a new
//! kernel (for a 32-bit ARM kernel, the zImage with its device tree appended) with the same
//! ramdisk, or a new ramdisk with the same kernel. Load addresses and page size stay, the command
//! line can change, and the `id` hash is recomputed.

use std::io::Write;

use anyhow::{Result, ensure};
use flate2::{Compression, write::GzEncoder};
use sha1::{Digest, Sha1};

const MAGIC: &[u8; 8] = b"ANDROID!";
const CMDLINE_OFFSET: usize = 0x40;
const ID_OFFSET: usize = 0x240;
const CMDLINE_LEN: usize = ID_OFFSET - CMDLINE_OFFSET;

fn u32_at(b: &[u8], off: usize) -> usize {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap()) as usize
}

/// The kernel and ramdisk of a plain v0 image, and its page size.
fn parts(stock: &[u8]) -> Result<(&[u8], &[u8], usize)> {
    ensure!(
        stock.len() > ID_OFFSET + 32 && &stock[..8] == MAGIC,
        "not an Android boot image"
    );
    let (ksize, rsize, ssize, page) = (
        u32_at(stock, 8),
        u32_at(stock, 16),
        u32_at(stock, 24),
        u32_at(stock, 36),
    );
    ensure!(
        u32_at(stock, 40) == 0 && ssize == 0,
        "only plain v0 images without a second stage are supported"
    );
    ensure!(
        page.is_power_of_two() && stock.len() >= page,
        "bad page size {page}"
    );
    let r0 = page + ksize.div_ceil(page) * page;
    ensure!(
        r0 + rsize <= stock.len(),
        "image is shorter than its header says"
    );
    Ok((&stock[page..page + ksize], &stock[r0..r0 + rsize], page))
}

/// A copy of `stock` with `kernel` as its kernel, and `cmdline` as its command line when given.
pub fn pack(stock: &[u8], kernel: &[u8], cmdline: Option<&str>) -> Result<Vec<u8>> {
    let (_, ramdisk, page) = parts(stock)?;
    ensure!(!kernel.is_empty(), "the kernel is empty");
    assemble(&stock[..page], kernel, ramdisk, cmdline)
}

/// A copy of `stock` with `ramdisk` as its ramdisk, and `append` added to its command line.
pub fn with_ramdisk(stock: &[u8], ramdisk: &[u8], append: Option<&str>) -> Result<Vec<u8>> {
    let (kernel, _, page) = parts(stock)?;
    let cmdline = append.map(|extra| {
        let old = &stock[CMDLINE_OFFSET..ID_OFFSET];
        let old = &old[..old.iter().position(|&c| c == 0).unwrap_or(old.len())];
        format!("{} {extra}", String::from_utf8_lossy(old))
    });
    assemble(&stock[..page], kernel, ramdisk, cmdline.as_deref())
}

/// Name, mode, contents and, for a device node, its major and minor numbers.
type Entry<'a> = (&'a str, u32, &'a [u8], (u32, u32));

/// A gzipped `newc` archive the kernel unpacks as its root: `/dev` with the console (init's first
/// stdout), `/proc`, `/sys`, and the files as executables.
pub fn ramdisk(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    const DIR: u32 = 0o040755;
    let mut entries: Vec<Entry> = ["dev", "proc", "sys"]
        .map(|d| (d, DIR, &[][..], (0, 0)))
        .to_vec();
    entries.push(("dev/console", 0o020600, &[], (5, 1)));
    for (name, data) in files {
        entries.push((name, 0o100755, data, (0, 0)));
    }
    entries.push(("TRAILER!!!", 0, &[], (0, 0)));

    let mut cpio = Vec::new();
    for (inode, (name, mode, data, (major, minor))) in (1u32..).zip(entries) {
        let (size, name_size) = (u32::try_from(data.len())?, u32::try_from(name.len() + 1)?);
        let fields = [
            inode, mode, 0, 0, 1, 0, size, 0, 0, major, minor, name_size, 0,
        ];
        cpio.extend_from_slice(b"070701");
        for field in fields {
            write!(cpio, "{field:08x}")?;
        }
        cpio.extend_from_slice(name.as_bytes());
        cpio.push(0);
        cpio.resize(cpio.len().next_multiple_of(4), 0);
        cpio.extend_from_slice(data);
        cpio.resize(cpio.len().next_multiple_of(4), 0);
    }
    let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
    gzip.write_all(&cpio)?;
    Ok(gzip.finish()?)
}

fn assemble(
    header: &[u8],
    kernel: &[u8],
    ramdisk: &[u8],
    cmdline: Option<&str>,
) -> Result<Vec<u8>> {
    let page = header.len();
    let align = |n: usize| n.div_ceil(page) * page;
    // The header page carries the load addresses, os version, name and the extra command line.
    let mut out = header.to_vec();
    out[8..12].copy_from_slice(&(kernel.len() as u32).to_le_bytes());
    out[16..20].copy_from_slice(&(ramdisk.len() as u32).to_le_bytes());
    if let Some(c) = cmdline {
        ensure!(
            c.len() < CMDLINE_LEN,
            "command line is longer than {} bytes",
            CMDLINE_LEN - 1
        );
        out[CMDLINE_OFFSET..ID_OFFSET].fill(0);
        out[CMDLINE_OFFSET..CMDLINE_OFFSET + c.len()].copy_from_slice(c.as_bytes());
    }
    let mut h = Sha1::new();
    for blob in [kernel, ramdisk, &[][..]] {
        h.update(blob);
        h.update((blob.len() as u32).to_le_bytes());
    }
    out[ID_OFFSET..ID_OFFSET + 32].fill(0);
    out[ID_OFFSET..ID_OFFSET + 20].copy_from_slice(h.finalize().as_slice());
    for blob in [kernel, ramdisk] {
        out.extend_from_slice(blob);
        out.resize(align(out.len()), 0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A v0 image: 2 KiB pages, 3000-byte kernel of 0xAA, 100-byte ramdisk of 0x55, kernel at 0x40008000.
    fn stock() -> Vec<u8> {
        let mut b = vec![0u8; 2048 + 4096 + 2048];
        b[..8].copy_from_slice(MAGIC);
        for (off, v) in [(8, 3000u32), (12, 0x4000_8000), (16, 100), (36, 2048)] {
            b[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        b[CMDLINE_OFFSET..CMDLINE_OFFSET + 8].copy_from_slice(b"root=old");
        b[2048..2048 + 3000].fill(0xaa);
        b[2048 + 4096..2048 + 4096 + 100].fill(0x55);
        b
    }

    #[test]
    fn swaps_the_kernel_and_keeps_the_rest() {
        let kernel = vec![0x11u8; 5000];
        let img = pack(&stock(), &kernel, None).unwrap();
        assert_eq!(u32_at(&img, 8), 5000);
        assert_eq!(u32_at(&img, 12), 0x4000_8000, "load address kept");
        assert_eq!(&img[CMDLINE_OFFSET..CMDLINE_OFFSET + 8], b"root=old");
        assert_eq!(&img[2048..2048 + 5000], &kernel[..]);
        // 5000 bytes round up to 3 pages, so the ramdisk starts at 2048 + 6144.
        let r0 = 2048 + 6144;
        assert_eq!(&img[r0..r0 + 100], &[0x55u8; 100][..]);
        assert_eq!(img.len(), r0 + 2048);
        let mut h = Sha1::new();
        h.update(&kernel);
        h.update(5000u32.to_le_bytes());
        h.update([0x55u8; 100]);
        h.update(100u32.to_le_bytes());
        h.update(0u32.to_le_bytes());
        assert_eq!(&img[ID_OFFSET..ID_OFFSET + 20], h.finalize().as_slice());
    }

    #[test]
    fn replaces_the_command_line() {
        let img = pack(&stock(), &[1, 2, 3], Some("console=tty0")).unwrap();
        assert_eq!(&img[CMDLINE_OFFSET..CMDLINE_OFFSET + 13], b"console=tty0\0");
        assert!(pack(&stock(), &[1], Some(&"x".repeat(512))).is_err());
    }

    #[test]
    fn swaps_the_ramdisk_and_appends_to_the_command_line() {
        let files = [("init".to_string(), b"#!x".to_vec())];
        let ramdisk = ramdisk(&files).unwrap();
        let img = with_ramdisk(&stock(), &ramdisk, Some("panic=5")).unwrap();
        assert_eq!(&img[2048..2048 + 3000], &[0xaau8; 3000][..], "kernel kept");
        assert_eq!(u32_at(&img, 16), ramdisk.len());
        assert_eq!(
            &img[CMDLINE_OFFSET..CMDLINE_OFFSET + 17],
            b"root=old panic=5\0"
        );

        let mut cpio = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&ramdisk[..]), &mut cpio)
            .unwrap();
        assert_eq!(cpio.len() % 4, 0);
        let text = String::from_utf8_lossy(&cpio);
        for name in ["dev/console\0", "init\0", "TRAILER!!!\0", "#!x"] {
            assert!(text.contains(name), "{name:?} is missing");
        }
    }

    #[test]
    fn refuses_what_is_not_a_plain_v0_image() {
        assert!(pack(&[0u8; 4096], &[1], None).is_err());
        let mut v1 = stock();
        v1[40] = 1;
        assert!(pack(&v1, &[1], None).is_err());
        assert!(pack(&stock(), &[], None).is_err());
    }
}

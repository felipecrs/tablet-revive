//! Replace instruction words inside the kernel of an Android boot image (header v0, the format
//! Allwinner tablets use) and fix the image's `id` hash. The kernel must be stored as a raw
//! image, so a patch keeps every size and offset; each patch states the bytes it expects to
//! replace, so a different firmware build is refused instead of corrupted.

use anyhow::{Context, Result, bail, ensure};
use sha1::{Digest, Sha1};

const MAGIC: &[u8; 8] = b"ANDROID!";
const ID_OFFSET: usize = 0x240;

pub struct Patch {
    pub vaddr: u64,
    pub old: Vec<u8>,
    pub new: Vec<u8>,
}

impl Patch {
    /// `ADDR:OLD:NEW`, e.g. `0xc05a0104:e1550003:e3530000`. OLD and NEW are instruction words as
    /// a disassembler prints them: 8 hex digits (32 bits) or 4 (16 bits), stored little-endian.
    pub fn parse(spec: &str) -> Result<Self> {
        let [addr, old, new] = spec.split(':').collect::<Vec<_>>()[..] else {
            bail!("patch {spec:?} is not ADDR:OLD:NEW");
        };
        let vaddr =
            u64::from_str_radix(addr.trim_start_matches("0x"), 16).context("bad address")?;
        let (old, new) = (word(old)?, word(new)?);
        ensure!(
            old.len() == new.len(),
            "OLD and NEW differ in size in {spec:?}"
        );
        Ok(Self { vaddr, old, new })
    }
}

fn word(hex: &str) -> Result<Vec<u8>> {
    let v = u32::from_str_radix(hex, 16).with_context(|| format!("bad hex word {hex:?}"))?;
    match hex.len() {
        8 => Ok(v.to_le_bytes().to_vec()),
        4 => Ok((v as u16).to_le_bytes().to_vec()),
        _ => bail!("word {hex:?} must be 4 or 8 hex digits"),
    }
}

fn u32_at(b: &[u8], off: usize) -> usize {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap()) as usize
}

/// Applies `patches` to the kernel in `img` (whose first byte is at `kernel_base`) and rewrites
/// the id hash. On error `img` is unchanged. Returns the number of bytes changed in the kernel.
pub fn patch(img: &mut [u8], kernel_base: u64, patches: &[Patch]) -> Result<usize> {
    ensure!(
        img.len() > ID_OFFSET + 32 && &img[..8] == MAGIC,
        "not an Android boot image"
    );
    let (ksize, rsize, ssize, page) = (
        u32_at(img, 8),
        u32_at(img, 16),
        u32_at(img, 24),
        u32_at(img, 36),
    );
    ensure!(
        u32_at(img, 40) == 0,
        "boot header has a dtb size or version set; only plain v0 images are supported"
    );
    ensure!(page.is_power_of_two(), "bad page size {page}");
    let align = |n: usize| n.div_ceil(page) * page;
    let (k0, r0) = (page, page + align(ksize));
    let s0 = r0 + align(rsize);
    ensure!(
        s0 + ssize <= img.len(),
        "image is shorter than its header says"
    );

    let mut changes = Vec::new();
    for p in patches {
        let off = p.vaddr.checked_sub(kernel_base).map(|o| o as usize);
        let Some(off) = off.filter(|o| o + p.old.len() <= ksize) else {
            bail!(
                "{:#x} is outside the kernel (base {kernel_base:#x}, {ksize} bytes)",
                p.vaddr
            );
        };
        let have = &img[k0 + off..k0 + off + p.old.len()];
        ensure!(
            have == p.old,
            "kernel bytes at {:#x} are {have:02x?}, expected {:02x?}: wrong firmware build?",
            p.vaddr,
            p.old
        );
        changes.push((k0 + off, &p.new));
    }
    let mut changed = 0;
    for (at, new) in changes {
        changed += img[at..at + new.len()]
            .iter()
            .zip(new.iter())
            .filter(|(a, b)| a != b)
            .count();
        img[at..at + new.len()].copy_from_slice(new);
    }
    let mut h = Sha1::new();
    for (start, len) in [(k0, ksize), (r0, rsize), (s0, ssize)] {
        h.update(&img[start..start + len]);
        h.update((len as u32).to_le_bytes());
    }
    img[ID_OFFSET..ID_OFFSET + 20].copy_from_slice(h.finalize().as_slice());
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A v0 image: 2 KiB pages, 4 KiB kernel filled with 0xAA, 100-byte ramdisk, no second stage.
    fn image() -> Vec<u8> {
        let mut b = vec![0u8; 2048 + 4096 + 2048];
        b[..8].copy_from_slice(MAGIC);
        for (off, v) in [(8, 4096u32), (16, 100), (36, 2048)] {
            b[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        b[2048..2048 + 4096].fill(0xaa);
        b[2048 + 4096..2048 + 4096 + 100].fill(0x55);
        b
    }

    #[test]
    fn patches_kernel_and_rewrites_only_id() {
        let (mut img, stock) = (image(), image());
        let p = Patch {
            vaddr: 0xc000_0104,
            old: word("aaaaaaaa").unwrap(),
            new: word("e3530000").unwrap(),
        };
        let n = patch(&mut img, 0xc000_0000, &[p]).unwrap();
        assert_eq!(n, 4);
        let diff: Vec<usize> = (0..img.len()).filter(|&i| img[i] != stock[i]).collect();
        assert!(
            diff.iter()
                .all(|&i| (2048 + 0x104..2048 + 0x108).contains(&i)
                    || (ID_OFFSET..ID_OFFSET + 20).contains(&i))
        );
        assert_eq!(&img[2048 + 0x104..2048 + 0x108], &[0x00, 0x00, 0x53, 0xe3]);
        // The id is the SHA-1 of kernel, size, ramdisk, size, empty second stage, size 0.
        let mut h = Sha1::new();
        h.update(&img[2048..2048 + 4096]);
        h.update(4096u32.to_le_bytes());
        h.update(&img[2048 + 4096..2048 + 4096 + 100]);
        h.update(100u32.to_le_bytes());
        h.update(0u32.to_le_bytes());
        assert_eq!(&img[ID_OFFSET..ID_OFFSET + 20], h.finalize().as_slice());
    }

    #[test]
    fn refuses_other_builds_without_touching_the_image() {
        let (mut img, stock) = (image(), image());
        let wrong = Patch {
            vaddr: 0xc000_0104,
            old: word("e1550003").unwrap(),
            new: word("e3530000").unwrap(),
        };
        assert!(patch(&mut img, 0xc000_0000, &[wrong]).is_err());
        let outside = Patch {
            vaddr: 0xc000_2000,
            old: word("aaaaaaaa").unwrap(),
            new: word("e3530000").unwrap(),
        };
        assert!(patch(&mut img, 0xc000_0000, &[outside]).is_err());
        assert_eq!(img, stock);
    }

    #[test]
    fn parses_specs() {
        let p = Patch::parse("0xc05a0108:1a000005:11550003").unwrap();
        assert_eq!(
            (p.vaddr, p.old, p.new),
            (0xc05a0108, vec![5, 0, 0, 0x1a], vec![3, 0, 0x55, 0x11])
        );
        assert!(Patch::parse("0x10:aaaa:bbbbbbbb").is_err());
        assert!(Patch::parse("nonsense").is_err());
    }
}

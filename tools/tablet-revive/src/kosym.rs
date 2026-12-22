//! Cut a data symbol out of a 32-bit little-endian ELF object, such as a kernel module. Vendor
//! drivers keep touch-controller and Wi-Fi firmware as C arrays; mainline drivers load the same
//! bytes from a file, so the array can be saved as that file.

use anyhow::{Context, Result, bail, ensure};

fn u16_at(b: &[u8], off: usize) -> Result<usize> {
    let v = b.get(off..off + 2).context("ELF file is cut short")?;
    Ok(u16::from_le_bytes(v.try_into().unwrap()) as usize)
}

fn u32_at(b: &[u8], off: usize) -> Result<usize> {
    let v = b.get(off..off + 4).context("ELF file is cut short")?;
    Ok(u32::from_le_bytes(v.try_into().unwrap()) as usize)
}

/// The bytes of the object symbol `name`, from the section it lives in.
pub fn symbol_bytes<'a>(elf: &'a [u8], name: &str) -> Result<&'a [u8]> {
    ensure!(
        elf.get(..4) == Some(b"\x7fELF") && elf.get(4) == Some(&1) && elf.get(5) == Some(&1),
        "not a 32-bit little-endian ELF file"
    );
    let (shoff, shentsize, shnum) = (u32_at(elf, 0x20)?, u16_at(elf, 0x2e)?, u16_at(elf, 0x30)?);
    // (type, file offset, size, link) of section `i`
    let section = |i: usize| -> Result<(usize, usize, usize, usize)> {
        let at = shoff + i * shentsize;
        Ok((
            u32_at(elf, at + 4)?,
            u32_at(elf, at + 16)?,
            u32_at(elf, at + 20)?,
            u32_at(elf, at + 24)?,
        ))
    };
    for i in 0..shnum {
        let (kind, off, size, link) = section(i)?;
        if kind != 2 {
            continue; // SHT_SYMTAB
        }
        let (_, stroff, strsize, _) = section(link)?;
        let strtab = elf
            .get(stroff..stroff + strsize)
            .context("string table is cut short")?;
        for sym in 0..size / 16 {
            let at = off + sym * 16;
            let start = u32_at(elf, at)?;
            let sym_name = strtab.get(start..).context("bad symbol name")?;
            let end = sym_name.iter().position(|&c| c == 0).unwrap_or(0);
            if &sym_name[..end] != name.as_bytes() {
                continue;
            }
            let (value, len, shndx) = (
                u32_at(elf, at + 4)?,
                u32_at(elf, at + 8)?,
                u16_at(elf, at + 14)?,
            );
            ensure!(len > 0, "symbol {name} has no size");
            ensure!(
                shndx != 0 && shndx < shnum,
                "symbol {name} is not defined in a section"
            );
            let (sec_kind, sec_off, sec_size, _) = section(shndx)?;
            ensure!(sec_kind != 8, "symbol {name} is in a section without data");
            ensure!(
                value + len <= sec_size,
                "symbol {name} runs past its section"
            );
            return elf
                .get(sec_off + value..sec_off + value + len)
                .context("symbol data is cut short");
        }
    }
    bail!("no symbol named {name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal ELF32: null, `.rodata` (16 bytes, symbol `fw` at 4 with size 8), `.symtab`, `.strtab`.
    fn elf() -> Vec<u8> {
        let rodata: Vec<u8> = (0u8..16).collect();
        let strtab = b"\0fw\0";
        let mut symtab = vec![0u8; 16]; // the null symbol
        let mut s = [0u8; 16];
        s[0..4].copy_from_slice(&1u32.to_le_bytes()); // name offset
        s[4..8].copy_from_slice(&4u32.to_le_bytes()); // value
        s[8..12].copy_from_slice(&8u32.to_le_bytes()); // size
        s[12] = 1; // OBJECT
        s[14..16].copy_from_slice(&1u16.to_le_bytes()); // section 1
        symtab.extend_from_slice(&s);

        let mut b = vec![0u8; 0x34];
        b[..6].copy_from_slice(b"\x7fELF\x01\x01");
        let (ro, st, sr) = (b.len(), b.len() + 16, b.len() + 16 + 32);
        b.extend_from_slice(&rodata);
        b.extend_from_slice(&symtab);
        b.extend_from_slice(strtab);
        let shoff = b.len();
        b[0x20..0x24].copy_from_slice(&(shoff as u32).to_le_bytes());
        b[0x2e..0x30].copy_from_slice(&40u16.to_le_bytes());
        b[0x30..0x32].copy_from_slice(&4u16.to_le_bytes());
        let mut sh = |kind: u32, off: usize, size: usize, link: u32| {
            let mut h = [0u8; 40];
            h[4..8].copy_from_slice(&kind.to_le_bytes());
            h[16..20].copy_from_slice(&(off as u32).to_le_bytes());
            h[20..24].copy_from_slice(&(size as u32).to_le_bytes());
            h[24..28].copy_from_slice(&link.to_le_bytes());
            b.extend_from_slice(&h);
        };
        sh(0, 0, 0, 0);
        sh(1, ro, 16, 0);
        sh(2, st, 32, 3);
        sh(3, sr, 4, 0);
        b
    }

    #[test]
    fn finds_a_symbol_and_its_bytes() {
        assert_eq!(
            symbol_bytes(&elf(), "fw").unwrap(),
            &[4, 5, 6, 7, 8, 9, 10, 11]
        );
    }

    #[test]
    fn refuses_what_is_not_there() {
        assert!(symbol_bytes(&elf(), "other").is_err());
        assert!(symbol_bytes(b"not an elf file", "fw").is_err());
        let mut cut = elf();
        cut.truncate(100);
        assert!(symbol_bytes(&cut, "fw").is_err());
    }
}

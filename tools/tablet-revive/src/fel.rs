//! Allwinner FEL: the boot ROM's USB mode (`1f3a:efe8`). A PC can read and write the SoC's memory
//! and start code in it, with no serial port. The protocol is the one `sunxi-fel` speaks
//! (linux-sunxi/sunxi-tools, `fel_lib.c`): every transfer is wrapped in a 32-byte "AWUC" request
//! and answered with a 13-byte "AWUS" status. On Windows the device needs a WinUSB driver bound to
//! `VID_1F3A&PID_EFE8` (Zadig does it).

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;
use nusb::descriptors::TransferType;
use nusb::transfer::{Buffer, Bulk, Direction, In, Out};
use nusb::{Endpoint, MaybeFuture};

use crate::profile::Soc;

const VID: u16 = 0x1f3a;
const PID: u16 = 0xefe8;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CHUNK: usize = 512 * 1024;

const AW_USB_READ: u16 = 0x11;
const AW_USB_WRITE: u16 = 0x12;
const AW_FEL_VERSION: u32 = 0x001;
const AW_FEL_WRITE: u32 = 0x101;
const AW_FEL_EXEC: u32 = 0x102;
const AW_FEL_READ: u32 = 0x103;

#[derive(Subcommand)]
pub enum FelCmd {
    /// Print the boot ROM's version block: SoC id, protocol, scratch address
    Version,
    /// Read memory into a file
    Read {
        #[arg(value_parser = parse_u32)]
        address: u32,
        #[arg(value_parser = parse_u32)]
        length: u32,
        output: PathBuf,
    },
    /// Write a file into memory
    Write {
        #[arg(value_parser = parse_u32)]
        address: u32,
        input: PathBuf,
    },
    /// Clear the bootloader flag and reset the SoC, so the tablet boots normally (Android)
    Reset,
    /// Start code at an address
    Exec {
        #[arg(value_parser = parse_u32)]
        address: u32,
    },
}

/// ARM code run from the scratch area: zero the RTC register that holds the bootloader flag, then
/// reset through the watchdog (sun6i layout). Assembled from `reset.S` in
/// devices/multilaser-m9s-go/mainline/fel/; `reset_stub` puts the device's two addresses in its
/// literal pool.
const RESET_STUB: [u8; 52] = [
    0x1c, 0x00, 0x9f, 0xe5, 0x00, 0x10, 0xa0, 0xe3, 0x00, 0x10, 0x80, 0xe5, 0x14, 0x00, 0x9f, 0xe5,
    0x14, 0x10, 0x9f, 0xe5, 0x14, 0x10, 0x80, 0xe5, 0x10, 0x10, 0x9f, 0xe5, 0x18, 0x10, 0x80, 0xe5,
    0xfe, 0xff, 0xff, 0xea, 0x18, 0x01, 0x00, 0x07, 0xa0, 0x90, 0x00, 0x03, 0x01, 0x00, 0xaa, 0x16,
    0x11, 0x00, 0xaa, 0x16,
];

fn reset_stub(soc: &Soc) -> [u8; 52] {
    let mut stub = RESET_STUB;
    stub[36..40].copy_from_slice(&soc.boot_flag.to_le_bytes());
    stub[40..44].copy_from_slice(&soc.watchdog.to_le_bytes());
    stub
}

fn parse_u32(s: &str) -> Result<u32, String> {
    let (digits, radix) = match s.strip_prefix("0x") {
        Some(h) => (h, 16),
        None => (s, 10),
    };
    u32::from_str_radix(digits, radix).map_err(|e| format!("{s}: {e}"))
}

/// The 32-byte request that precedes every bulk transfer.
fn usb_request(kind: u16, length: u32) -> [u8; 32] {
    let mut r = [0u8; 32];
    r[..4].copy_from_slice(b"AWUC");
    r[8..12].copy_from_slice(&length.to_le_bytes());
    r[12..16].copy_from_slice(&0x0c00_0000u32.to_le_bytes());
    r[16..18].copy_from_slice(&kind.to_le_bytes());
    r[18..22].copy_from_slice(&length.to_le_bytes());
    r
}

/// The 16-byte FEL command carried inside a USB write.
fn fel_request(cmd: u32, address: u32, length: u32) -> [u8; 16] {
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(&cmd.to_le_bytes());
    r[4..8].copy_from_slice(&address.to_le_bytes());
    r[8..12].copy_from_slice(&length.to_le_bytes());
    r
}

#[derive(Debug, PartialEq)]
struct Version {
    signature: String,
    soc_id: u32,
    protocol: u16,
    scratchpad: u32,
}

fn parse_version(b: &[u8]) -> Result<Version> {
    ensure!(
        b.len() >= 24,
        "version block is {} bytes, expected 32",
        b.len()
    );
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    Ok(Version {
        signature: String::from_utf8_lossy(&b[..8])
            .trim_end_matches('\0')
            .to_string(),
        soc_id: (word(8) >> 8) & 0xffff,
        protocol: u16::from_le_bytes(b[16..18].try_into().unwrap()),
        scratchpad: word(20),
    })
}

pub struct Fel {
    out: Endpoint<Bulk, Out>,
    inp: Endpoint<Bulk, In>,
}

impl Fel {
    pub fn open() -> Result<Self> {
        let info = nusb::list_devices()
            .wait()?
            .find(|d| d.vendor_id() == VID && d.product_id() == PID)
            .context("no FEL device (1f3a:efe8); `adb reboot efex` puts the tablet in FEL mode")?;
        let device = info.open().wait().context(
            "cannot open the FEL device; on Windows bind WinUSB to VID_1F3A&PID_EFE8 with Zadig (manual-steps.md)",
        )?;
        let interface = device.claim_interface(0).wait()?;
        let (mut ep_out, mut ep_in) = (None, None);
        for alt in interface.descriptors() {
            for ep in alt.endpoints() {
                if ep.transfer_type() != TransferType::Bulk {
                    continue;
                }
                match ep.direction() {
                    Direction::In => ep_in = Some(ep.address()),
                    Direction::Out => ep_out = Some(ep.address()),
                }
            }
        }
        // No clear_halt here: it resets only the host side's data toggle, the boot ROM keeps its own,
        // and the first transfer of the next process is then dropped (seen 2026-12-22).
        let out = interface.endpoint::<Bulk, Out>(ep_out.context("no bulk OUT endpoint")?)?;
        let inp = interface.endpoint::<Bulk, In>(ep_in.context("no bulk IN endpoint")?)?;
        Ok(Self { out, inp })
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<()> {
        for chunk in data.chunks(MAX_CHUNK) {
            let c = self.out.transfer_blocking(Buffer::from(chunk), TIMEOUT);
            c.status.context("USB write failed")?;
            ensure!(c.actual_len == chunk.len(), "short USB write");
        }
        Ok(())
    }

    fn bulk_in(&mut self, len: usize) -> Result<Vec<u8>> {
        let mps = self.inp.max_packet_size();
        let mut got = Vec::with_capacity(len);
        while got.len() < len {
            let want = (len - got.len()).min(MAX_CHUNK);
            // an IN transfer must be a whole number of packets; a short packet ends it early
            let c = self
                .inp
                .transfer_blocking(Buffer::new(want.div_ceil(mps) * mps), TIMEOUT);
            c.status.context("USB read failed")?;
            got.extend_from_slice(&c.buffer[..c.actual_len]);
        }
        ensure!(
            got.len() == len,
            "device sent {} bytes, expected {len}",
            got.len()
        );
        Ok(got)
    }

    fn status(&mut self) -> Result<()> {
        let r = self.bulk_in(13)?;
        ensure!(r.starts_with(b"AWUS"), "bad status block {:02x?}", &r[..4]);
        Ok(())
    }

    fn usb_write(&mut self, data: &[u8]) -> Result<()> {
        self.bulk_out(&usb_request(AW_USB_WRITE, data.len() as u32))?;
        self.bulk_out(data)?;
        self.status()
    }

    fn usb_read(&mut self, len: usize) -> Result<Vec<u8>> {
        self.bulk_out(&usb_request(AW_USB_READ, len as u32))?;
        let data = self.bulk_in(len)?;
        self.status()?;
        Ok(data)
    }

    fn command(&mut self, cmd: u32, address: u32, length: u32) -> Result<()> {
        self.usb_write(&fel_request(cmd, address, length))
    }

    fn fel_status(&mut self) -> Result<()> {
        self.usb_read(8).map(|_| ())
    }

    fn version(&mut self) -> Result<Version> {
        self.command(AW_FEL_VERSION, 0, 0)?;
        let block = self.usb_read(32)?;
        self.fel_status()?;
        parse_version(&block)
    }

    fn read(&mut self, address: u32, length: u32) -> Result<Vec<u8>> {
        self.command(AW_FEL_READ, address, length)?;
        let data = self.usb_read(length as usize)?;
        self.fel_status()?;
        Ok(data)
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<()> {
        self.command(AW_FEL_WRITE, address, data.len() as u32)?;
        self.usb_write(data)?;
        self.fel_status()
    }

    fn exec(&mut self, address: u32) -> Result<()> {
        self.command(AW_FEL_EXEC, address, 0)?;
        self.fel_status()
    }
}

/// `soc` is asked for only by `reset`.
pub fn run(cmd: FelCmd, soc: impl FnOnce() -> Result<Soc>) -> Result<()> {
    // before the tablet is touched, so that a missing device file says so
    let stub = match cmd {
        FelCmd::Reset => Some(reset_stub(&soc()?)),
        _ => None,
    };
    let mut fel = Fel::open()?;
    match cmd {
        FelCmd::Version => {
            let v = fel.version()?;
            println!(
                "{} soc_id {:#06x} protocol {} scratchpad {:#x}",
                v.signature, v.soc_id, v.protocol, v.scratchpad
            );
        }
        FelCmd::Read {
            address,
            length,
            output,
        } => {
            let data = fel.read(address, length)?;
            std::fs::write(&output, &data)
                .with_context(|| format!("writing {}", output.display()))?;
            println!(
                "{length} bytes from {address:#x} written: {}",
                output.display()
            );
        }
        FelCmd::Write { address, input } => {
            let data =
                std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            if data.is_empty() {
                bail!("{} is empty", input.display());
            }
            fel.write(address, &data)?;
            println!("{} bytes written to {address:#x}", data.len());
        }
        FelCmd::Reset => {
            let v = fel.version()?;
            fel.write(v.scratchpad, &stub.context("no reset code")?)?;
            // the SoC resets while answering, so a failed status read is expected
            let _ = fel.exec(v.scratchpad);
            println!("reset requested; the tablet boots from its flash now");
        }
        FelCmd::Exec { address } => {
            fel.exec(address)?;
            println!("started code at {address:#x}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_request_layout_matches_sunxi_fel() {
        let r = usb_request(AW_USB_WRITE, 0x10);
        assert_eq!(&r[..8], b"AWUC\0\0\0\0");
        assert_eq!(&r[8..12], &[0x10, 0, 0, 0]);
        assert_eq!(&r[12..16], &[0, 0, 0, 0x0c]);
        assert_eq!(&r[16..18], &[0x12, 0]);
        assert_eq!(&r[18..22], &[0x10, 0, 0, 0]);
        assert_eq!(r.len(), 32);
    }

    #[test]
    fn fel_request_layout() {
        let r = fel_request(AW_FEL_READ, 0x4000_0000, 0x200);
        assert_eq!(&r[..4], &[0x03, 0x01, 0, 0]);
        assert_eq!(&r[4..8], &0x4000_0000u32.to_le_bytes());
        assert_eq!(&r[8..12], &0x200u32.to_le_bytes());
    }

    #[test]
    fn version_block_parses() {
        let mut b = [0u8; 32];
        b[..8].copy_from_slice(b"AWUSBFEX");
        b[8..12].copy_from_slice(&0x0017_1800u32.to_le_bytes());
        b[16..18].copy_from_slice(&1u16.to_le_bytes());
        b[20..24].copy_from_slice(&0x7e00u32.to_le_bytes());
        assert_eq!(
            parse_version(&b).unwrap(),
            Version {
                signature: "AWUSBFEX".into(),
                soc_id: 0x1718,
                protocol: 1,
                scratchpad: 0x7e00
            }
        );
        assert!(parse_version(&b[..10]).is_err());
    }

    #[test]
    fn reset_stub_is_the_assembled_code_with_the_socs_addresses() {
        assert_eq!(&RESET_STUB[..4], &0xe59f001cu32.to_le_bytes());
        // the file the tool really reads: a typo in an address must fail here
        let m9s = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../devices/multilaser-m9s-go");
        let p = crate::profile::load(Some(&m9s), std::path::Path::new(".")).unwrap();
        let mut soc = *p.soc().unwrap();
        // the A50's own addresses give the bytes as assembled
        assert_eq!(reset_stub(&soc), RESET_STUB);
        assert_eq!((soc.fastboot_flag, soc.kernel_load), (0x5f, 0x4000_8000));
        // stub/start.S polls this one
        assert_eq!(p.mainline().unwrap().mailbox, 0x7fff_ff00);
        soc.boot_flag = 0x1111_1111;
        soc.watchdog = 0x2222_2222;
        assert_eq!(
            &reset_stub(&soc)[36..44],
            &[0x11, 0x11, 0x11, 0x11, 0x22, 0x22, 0x22, 0x22]
        );
    }

    #[test]
    fn addresses_parse_in_hex_and_decimal() {
        assert_eq!(parse_u32("0x40008000"), Ok(0x4000_8000));
        assert_eq!(parse_u32("512"), Ok(512));
        assert!(parse_u32("0xzz").is_err());
    }
}

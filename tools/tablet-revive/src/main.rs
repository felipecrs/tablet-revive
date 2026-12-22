//! tablet-revive: cross-platform helpers for reviving old Android tablets.
//! First command: `watch`, which follows the tablet's USB state so nobody waits on adb
//! while the tablet is really in fastboot (or in a boot loop). See
//! devices/multilaser-m9s-go/manual-steps.md for the human steps each state maps to.

mod backup;
mod bootpack;
mod bootpatch;
mod device;
mod fel;
mod fully;
mod kosym;
mod serial;
mod touch;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use nusb::MaybeFuture;

/// (vendor id, product id, state name, what it means)
/// Allwinner ids observed on a Multilaser M9S-Go (A50) on 2026-12-17. Add rows for other SoCs.
const KNOWN: &[(u16, u16, &str, &str)] = &[
    (
        0x1f3a,
        0x1010,
        "fastboot",
        "bootloader fastboot; confirm with `fastboot getvar product` (a hung one does not answer)",
    ),
    (
        0x1f3a,
        0xefe8,
        "early-boot",
        "Allwinner boot ROM / early boot; shows for about 4 s at every power-on, repeating means a boot loop",
    ),
    (0x1f3a, 0x1001, "android", "Android running with adb"),
];

#[derive(Parser)]
#[command(about = "Helpers for reviving old Android tablets")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print the USB ids this tool knows
    States,
    /// Follow the tablet's USB state and say what it means
    Watch {
        /// Stop when this state is reached (see `states`)
        #[arg(long)]
        until: Option<String>,
        /// Give up after this many seconds (exit code 2)
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
    /// Patch instruction words in the kernel inside a boot image and fix its id hash (writes a new file)
    BootPatch {
        input: PathBuf,
        output: PathBuf,
        /// Virtual address of the kernel image's first byte (from /proc/kallsyms `_text`)
        #[arg(long, value_parser = parse_hex)]
        kernel_base: u64,
        /// ADDR:OLD:NEW, repeatable; OLD is checked first, so another firmware build is refused
        #[arg(long = "patch", required = true)]
        patches: Vec<String>,
    },
    /// Build a boot image from a stock one with another kernel (a 32-bit ARM zImage with its device tree appended), keeping its ramdisk and load addresses (writes a new file)
    PackBoot {
        stock: PathBuf,
        kernel: PathBuf,
        output: PathBuf,
        /// Kernel command line; the stock one is kept without this
        #[arg(long)]
        cmdline: Option<String>,
    },
    /// Talk to the boot ROM over USB (FEL mode): read and write memory, run code
    Fel {
        #[command(subcommand)]
        cmd: fel::FelCmd,
    },
    /// Save a data symbol (a firmware array such as GSL1680_7INCH_FW) from a 32-bit ELF file, e.g. a kernel module, as a file
    ExtractSymbol {
        elf: PathBuf,
        symbol: String,
        output: PathBuf,
    },
    /// Make Fully Kiosk load a page over adb, no password: a path like /settings (on the start URL's host), a full URL, or nothing for the start URL
    LoadUrl {
        target: Option<String>,
        #[arg(long)]
        serial: Option<String>,
        #[arg(long, default_value = "com.fullykiosk.emm")]
        package: String,
    },
    /// Save a PNG of the tablet's screen (wakes it first if it is dozing). Can show private data
    Screen {
        /// adb serial; needed when more than one device is attached
        #[arg(long)]
        serial: Option<String>,
        #[arg(long, default_value = "screen.png")]
        out: PathBuf,
    },
    /// Save an app's data (settings, logins) and its apk so a reflash does not mean configuring again. Holds credentials
    Backup {
        out: PathBuf,
        #[arg(long)]
        serial: Option<String>,
        #[arg(long, default_value = "com.fullykiosk.emm")]
        package: String,
        /// Also save the Wi-Fi settings (they hold the Wi-Fi password)
        #[arg(long)]
        wifi: bool,
    },
    /// Put a backup back after a reflash: install the app, make it device owner, restore its data
    Restore {
        from: PathBuf,
        #[arg(long)]
        serial: Option<String>,
        #[arg(long)]
        wifi: bool,
        #[arg(long)]
        dry_run: bool,
        /// The user said yes in chat (restore overwrites the app's data)
        #[arg(long)]
        yes: bool,
    },
    /// Run a shell command on the test kernel's USB serial shell (1d6b:0104); exits with its status
    Serial {
        /// The command; or use --file, which no host shell can mangle
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        command: Option<String>,
        /// A script file to run on the tablet
        #[arg(long)]
        file: Option<PathBuf>,
        /// Serial port; found by USB id without it
        #[arg(long)]
        port: Option<String>,
        /// Wait this long for the port to appear (after a reboot into the test kernel)
        #[arg(long, default_value_t = 0)]
        wait: u64,
        #[arg(long, default_value_t = 30)]
        timeout: u64,
    },
    /// Test the touchscreen under the test kernel: says when to touch, then reports what arrived
    TouchTest {
        #[arg(long)]
        port: Option<String>,
        #[arg(long, default_value_t = 60)]
        seconds: u64,
        /// Keep the raw event dump here (default: a file in the temp folder)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Flash a boot image and wait until Android is back; checks the battery and both images first
    FlashBoot {
        image: PathBuf,
        /// The stock image to go back to; must differ from `image`
        #[arg(long)]
        rollback: PathBuf,
        /// Partition to flash: `boot`, or `recovery` to leave the boot image alone
        #[arg(long, default_value = "boot")]
        partition: String,
        #[arg(long)]
        serial: Option<String>,
        /// Refuse to flash below this battery percentage
        #[arg(long, default_value_t = 50)]
        min_battery: u8,
        /// Check everything and print the plan, change nothing
        #[arg(long)]
        dry_run: bool,
        /// The user said yes to this flash in chat (required unless --dry-run)
        #[arg(long)]
        yes: bool,
    },
}

fn parse_hex(s: &str) -> Result<u64, std::num::ParseIntError> {
    u64::from_str_radix(s.trim_start_matches("0x"), 16)
}

fn boot_patch(input: PathBuf, output: PathBuf, kernel_base: u64, specs: Vec<String>) -> Result<()> {
    if input == output {
        bail!("output must be a new file; keep the input as the rollback image");
    }
    let patches = specs
        .iter()
        .map(|s| bootpatch::Patch::parse(s))
        .collect::<Result<Vec<_>>>()?;
    let mut img = std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
    let changed = bootpatch::patch(&mut img, kernel_base, &patches)?;
    std::fs::write(&output, &img).with_context(|| format!("writing {}", output.display()))?;
    println!(
        "{} patches applied, {changed} kernel bytes changed, id hash rewritten: {}",
        patches.len(),
        output.display()
    );
    Ok(())
}

fn pack_boot(
    stock: PathBuf,
    kernel: PathBuf,
    output: PathBuf,
    cmdline: Option<String>,
) -> Result<()> {
    if stock == output {
        bail!("output must be a new file; keep the stock image as the rollback image");
    }
    let read = |p: &PathBuf| std::fs::read(p).with_context(|| format!("reading {}", p.display()));
    let img = bootpack::pack(&read(&stock)?, &read(&kernel)?, cmdline.as_deref())?;
    std::fs::write(&output, &img).with_context(|| format!("writing {}", output.display()))?;
    println!("{} bytes written: {}", img.len(), output.display());
    Ok(())
}

fn extract_symbol(elf: &std::path::Path, symbol: &str, output: &std::path::Path) -> Result<()> {
    let data = std::fs::read(elf).with_context(|| format!("reading {}", elf.display()))?;
    let bytes = kosym::symbol_bytes(&data, symbol)?;
    std::fs::write(output, bytes).with_context(|| format!("writing {}", output.display()))?;
    println!(
        "{} bytes of {symbol} written: {}",
        bytes.len(),
        output.display()
    );
    Ok(())
}

fn port_or_gadget(port: Option<String>, wait: Duration) -> Result<String> {
    match port {
        Some(p) => Ok(p),
        None => serial::wait_port(wait),
    }
}

fn serial_command(
    command: Option<String>,
    file: Option<PathBuf>,
    port: Option<String>,
    wait: u64,
    timeout: u64,
) -> Result<()> {
    let script = match file {
        Some(f) => {
            std::fs::read_to_string(&f).with_context(|| format!("reading {}", f.display()))?
        }
        None => command.context("a command or --file")?,
    };
    let port = port_or_gadget(port, Duration::from_secs(wait))?;
    let (out, status) = serial::Shell::open(&port)?.run(&script, Duration::from_secs(timeout))?;
    print!("{out}");
    if status != 0 {
        std::process::exit(status);
    }
    Ok(())
}

/// Names of the known states currently on USB; "none" if no known tablet is attached.
pub(crate) fn current_states() -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    for dev in nusb::list_devices().wait()? {
        let (v, p) = (dev.vendor_id(), dev.product_id());
        if let Some((_, _, name, _)) = KNOWN.iter().find(|k| k.0 == v && k.1 == p) {
            found.insert(name.to_string());
        }
    }
    if found.is_empty() {
        found.insert("none".into());
    }
    Ok(found)
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::States => {
            for (v, p, name, what) in KNOWN {
                println!("{v:04x}:{p:04x}  {name:<11} {what}");
            }
            Ok(())
        }
        Cmd::Watch { until, timeout } => watch(until, timeout),
        Cmd::BootPatch {
            input,
            output,
            kernel_base,
            patches,
        } => boot_patch(input, output, kernel_base, patches),
        Cmd::Fel { cmd } => fel::run(cmd),
        Cmd::ExtractSymbol {
            elf,
            symbol,
            output,
        } => extract_symbol(&elf, &symbol, &output),
        Cmd::PackBoot {
            stock,
            kernel,
            output,
            cmdline,
        } => pack_boot(stock, kernel, output, cmdline),
        Cmd::Backup {
            out,
            serial,
            package,
            wifi,
        } => backup::backup(&backup::Backup {
            serial: serial.as_deref(),
            package: &package,
            out: &out,
            wifi,
        }),
        Cmd::Restore {
            from,
            serial,
            wifi,
            dry_run,
            yes,
        } => backup::restore(&backup::Restore {
            serial: serial.as_deref(),
            from: &from,
            wifi,
            dry_run,
            yes,
        }),
        Cmd::LoadUrl {
            target,
            serial,
            package,
        } => fully::load_url(&fully::LoadUrl {
            serial: serial.as_deref(),
            package: &package,
            target: target.as_deref(),
        }),
        Cmd::Screen { serial, out } => device::screen(serial.as_deref(), &out),
        Cmd::Serial {
            command,
            file,
            port,
            wait,
            timeout,
        } => serial_command(command, file, port, wait, timeout),
        Cmd::TouchTest { port, seconds, out } => touch::run(&touch::TouchTest {
            port: port_or_gadget(port, Duration::ZERO)?,
            seconds,
            out: out.unwrap_or_else(|| std::env::temp_dir().join("tablet-revive-touch.od")),
        }),
        Cmd::FlashBoot {
            image,
            rollback,
            partition,
            serial,
            min_battery,
            dry_run,
            yes,
        } => device::flash_boot(&device::FlashBoot {
            serial: serial.as_deref(),
            image: &image,
            rollback: &rollback,
            partition: &partition,
            min_battery,
            dry_run,
            yes,
        }),
    }
}

/// Spots a boot loop: the tablet keeps appearing as "early-boot" and vanishing again without
/// ever reaching "android" or "fastboot" (3 times within 90 s).
#[derive(Default)]
struct LoopDetector {
    exits: Vec<Instant>,
    warned: bool,
}

impl LoopDetector {
    /// Feed one state change; returns true once, when a loop is first suspected.
    fn on_change(&mut self, prev: &BTreeSet<String>, now: &BTreeSet<String>, at: Instant) -> bool {
        if now.contains("android") || now.contains("fastboot") {
            self.exits.clear();
            self.warned = false;
            return false;
        }
        if prev.contains("early-boot") && now.contains("none") {
            self.exits.push(at);
        }
        self.exits
            .retain(|t| at.duration_since(*t) < Duration::from_secs(90));
        if self.exits.len() >= 3 && !self.warned {
            self.warned = true;
            return true;
        }
        false
    }
}

fn watch(until: Option<String>, timeout: u64) -> Result<()> {
    if let Some(u) = &until
        && !KNOWN.iter().any(|k| k.2 == u)
    {
        bail!("unknown state {u:?}; run `tablet-revive states`");
    }
    let start = Instant::now();
    let mut last: Option<BTreeSet<String>> = None;
    let mut detector = LoopDetector::default();
    while start.elapsed() < Duration::from_secs(timeout) {
        let now = current_states()?;
        if last.as_ref() != Some(&now) {
            let names: Vec<&str> = now.iter().map(String::as_str).collect();
            println!(
                "+{:>6.1}s  {}",
                start.elapsed().as_secs_f32(),
                names.join(" + ")
            );
            if let Some(prev) = &last
                && detector.on_change(prev, &now, Instant::now())
            {
                println!(
                    "          boot loop suspected: hold power until the screen is off, then hold Volume - and press power (manual-steps.md #5)"
                );
            }
            if let Some(u) = &until
                && now.contains(u.as_str())
            {
                return Ok(());
            }
            last = Some(now);
        }
        sleep(Duration::from_millis(300));
    }
    println!(
        "timeout after {timeout} s without reaching {}",
        until.as_deref().unwrap_or("any target")
    );
    std::process::exit(2);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str) -> BTreeSet<String> {
        BTreeSet::from([name.to_string()])
    }

    #[test]
    fn warns_on_third_early_boot_exit_and_resets_on_android() {
        let t0 = Instant::now();
        let mut d = LoopDetector::default();
        let mut warned = Vec::new();
        for i in 0..4 {
            let at = t0 + Duration::from_secs(14 * i);
            d.on_change(&s("none"), &s("early-boot"), at);
            warned.push(d.on_change(&s("early-boot"), &s("none"), at + Duration::from_secs(4)));
        }
        assert_eq!(warned, [false, false, true, false]);
        assert!(!d.on_change(&s("none"), &s("android"), t0 + Duration::from_secs(60)));
        assert!(d.exits.is_empty());
    }
}

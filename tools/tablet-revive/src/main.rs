//! tablet-revive: cross-platform helpers for reviving old Android tablets.
//! First command: `watch`, which follows the tablet's USB state so nobody waits on adb
//! while the tablet is really in fastboot (or in a boot loop). See
//! devices/multilaser-m9s-go/manual-steps.md for the human steps each state maps to.

mod backup;
mod bootpack;
mod bootpatch;
mod container;
mod device;
mod download;
mod fel;
mod fully;
mod kexec;
mod kosym;
mod lock;
mod pattern;
mod ramboot;
mod shell;
mod timing;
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
    /// Run a shell command on the test kernel (USB network, else USB serial); exits with its status
    Shell {
        /// The command; or use --file, which no host shell can mangle
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        command: Option<String>,
        /// A script file to run on the tablet
        #[arg(long)]
        file: Option<PathBuf>,
        /// Use this serial port instead of looking for the tablet
        #[arg(long)]
        port: Option<String>,
        /// Wait this long for the tablet (after a reboot into the test kernel)
        #[arg(long, default_value_t = 0)]
        wait: u64,
        #[arg(long, default_value_t = 30)]
        timeout: u64,
    },
    /// Copy a file to the test kernel over the USB network and check it arrived whole
    Push {
        file: PathBuf,
        /// Path on the tablet, such as /dev/x.ko
        remote: String,
        #[arg(long, default_value_t = 0)]
        wait: u64,
    },
    /// Start another kernel on the running test kernel (no flash); a hung one resets itself
    Kexec {
        zimage: PathBuf,
        dtb: PathBuf,
        /// Seconds the new kernel has to answer before the tablet resets to Android
        #[arg(long, default_value_t = 90)]
        safety: u64,
        /// Seconds the session lasts once it answers
        #[arg(long, default_value_t = 2700)]
        session: u64,
    },
    /// Print a function of a binary (ELF, .ko, .o) as C: zword, then Ghidra where zword has gaps
    Decompile {
        file: PathBuf,
        /// Function name, or an address written with 0x
        function: String,
        #[arg(long, value_enum, default_value_t = container::Decompiler::Auto)]
        with: container::Decompiler,
    },
    /// Download a ROM or tool: resumes, checks a SHA-256, handles SourceForge
    Download {
        url: String,
        /// Where to save it (default: the URL's file name, here)
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        sha256: Option<String>,
    },
    /// Build the test kernel in Docker and run it from RAM with the bootloader (nothing is flashed)
    Boot {
        /// The device's mainline folder, with docker.sh and build.sh
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// adb serial, to leave Android when more than one device is attached
        #[arg(long)]
        serial: Option<String>,
    },
    /// Rebuild the test kernel in Docker and start it on the running one (kexec)
    Dev {
        /// The device's mainline folder, with docker.sh and build.sh
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Build the SD card's Alpine system and write it to the card (erases it)
    Card {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// The card gets erased: the user said so
        #[arg(long)]
        yes: bool,
    },
    /// Run the kernel's own review checks on the patches (checkpatch, device tree schemas)
    Check {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Hold the tablet (other TABLET_OWNERs' commands refuse); without a name, say who holds it
    /// and who waits
    Lock {
        owner: Option<String>,
        #[arg(long, default_value_t = 30)]
        minutes: u64,
        /// Stand in line until the tablet is free, for at most this many minutes
        #[arg(long, num_args = 0..=1, default_missing_value = "120", requires = "owner")]
        wait: Option<u64>,
        /// Go to the head of the line: for a short job someone is waiting on
        #[arg(long, requires = "wait")]
        first: bool,
    },
    /// Let go of the tablet
    Unlock { owner: String },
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
    /// Colour bars, a grey ramp and an edge frame on the test kernel's screen, to check by eye
    Pattern {
        /// Also turn the screen bright, dim and off in turns, until drawn again or rebooted
        #[arg(long)]
        cycle: bool,
    },
    /// Flash a boot image and wait until Android is back; checks the battery and both images first
    FlashBoot {
        image: PathBuf,
        /// The stock image to go back to; must differ from `image`
        #[arg(long)]
        rollback: PathBuf,
        /// Partition to flash: `boot`, or `recovery` to leave the boot image alone
        #[arg(long, default_value = "boot", value_parser = ["boot", "recovery"])]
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

/// Whether two paths name one file, however each is written.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(x), Ok(y)) if x == y
        )
}

fn boot_patch(input: PathBuf, output: PathBuf, kernel_base: u64, specs: Vec<String>) -> Result<()> {
    if same_file(&input, &output) {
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
    if same_file(&stock, &output) {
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

fn shell_command(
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
    let mut shell = shell::Shell::connect(port.as_deref(), Duration::from_secs(wait))?;
    let (out, status) = shell.run(&script, Duration::from_secs(timeout))?;
    print!("{out}");
    if status != 0 {
        return Err(Exit(status).into());
    }
    Ok(())
}

/// The folder under `$HOME` (Linux side) with this session's kernel tree and outputs.
fn a50() -> String {
    std::env::var("A50").unwrap_or_else(|_| "a50".into())
}

/// A file of the build's output folder (`$HOME/a50/out` on the Linux side), as a host path.
fn built(name: &str) -> Result<PathBuf> {
    let home = container::linux_output("printenv", &["HOME"])?;
    let path = format!("{home}/{}/out/{name}", a50());
    Ok(if cfg!(windows) {
        container::linux_output("wslpath", &["-w", &path])?.into()
    } else {
        path.into()
    })
}

fn build(dir: &std::path::Path, env: &[&str], script: &str) -> Result<()> {
    if in_build_container(dir, env, script)? != 0 {
        bail!("{script} failed");
    }
    Ok(())
}

fn boot(dir: &std::path::Path, serial: Option<String>) -> Result<()> {
    timing::step("build", || build(dir, &["BOOT_SECONDS=100000"], "build.sh"))?;
    timing::step("start stub", || {
        build(dir, &["WATCH_SECONDS=2700"], "stub/build.sh")
    })?;
    let kernel = built("kernel-stub.bin")?;
    timing::step("to the bootloader", || {
        ramboot::to_fastboot(serial.as_deref())
    })?;
    let mut shell = timing::step("boot from RAM", || {
        ramboot::boot(&kernel)?;
        // the network, not the serial port: with a system on the card the port is there long
        // before its login
        shell::Shell::net(Duration::from_secs(120))
    })?;
    let (release, _) = shell.run("uname -r", Duration::from_secs(30))?;
    println!("test kernel {} is up", release.trim());
    Ok(())
}

fn card(dir: &std::path::Path, yes: bool) -> Result<()> {
    if !yes {
        bail!("this erases the SD card in the tablet: pass --yes once the user agreed");
    }
    let script = dir.join("rootfs/build.sh");
    timing::step("card image", || {
        let status = container::linux("env")
            .arg(format!("A50={}", a50()))
            .args(["bash", &container::guest_path(&script)?])
            .status()?;
        if !status.success() {
            bail!("rootfs/build.sh failed");
        }
        Ok(())
    })?;
    let path = built("card/disk.img")?;
    let image = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut shell = shell::Shell::net(Duration::from_secs(10))?;
    let (_, on_card) = shell.run("test -f /etc/a50-root", Duration::from_secs(20))?;
    if on_card == 0 {
        bail!("the tablet runs from the card itself: start it with CARD_ROOT=0 first");
    }
    timing::step("write the card and check it", || {
        shell.write_image(&image, "/dev/mmcblk0")
    })?;
    println!("{} MB on the card", image.len() / 1_000_000);
    Ok(())
}

/// Runs a script of the mainline folder in the build container; returns its exit status.
fn in_build_container(dir: &std::path::Path, env: &[&str], script: &str) -> Result<i32> {
    let runner = dir.join("docker.sh");
    if !runner.is_file() {
        bail!(
            "{} is not there: give the device's mainline folder",
            runner.display()
        );
    }
    let card_root = std::env::var("CARD_ROOT").unwrap_or_else(|_| "1".into());
    let status = container::linux("env")
        .arg(format!("A50={}", a50()))
        .arg(format!("CARD_ROOT={card_root}"))
        .args(env)
        .args(["bash", &container::guest_path(&runner)?, "bash", script])
        .status()?;
    Ok(status.code().unwrap_or(1))
}

fn dev(dir: &std::path::Path) -> Result<()> {
    timing::step("build", || build(dir, &["BOOT_SECONDS=100000"], "build.sh"))?;
    kexec::run(&kexec::Kexec {
        zimage: &built("zImage")?,
        dtb: &built("sun8i-a50-multilaser-m9s-go.dtb")?,
        safety: 90,
        session: 2700,
    })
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

/// A command that ran but must end with this exit status (the tablet's command, a failed check).
#[derive(Debug)]
struct Exit(i32);

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "exit status {}", self.0)
    }
}

impl std::error::Error for Exit {}

fn main() {
    let cli = Cli::parse();
    let start = Instant::now();
    let code = match run(cli) {
        Ok(()) => 0,
        Err(e) => match e.downcast_ref::<Exit>() {
            Some(exit) => exit.0,
            None => {
                eprintln!("Error: {e:?}");
                1
            }
        },
    };
    if start.elapsed() >= Duration::from_secs(1) {
        eprintln!("[took {}]", timing::human(start.elapsed()));
    }
    std::process::exit(code);
}

fn run(cli: Cli) -> Result<()> {
    // what these run changes what another agent sees on the tablet
    if matches!(
        cli.cmd,
        Cmd::Shell { .. }
            | Cmd::Push { .. }
            | Cmd::Kexec { .. }
            | Cmd::Boot { .. }
            | Cmd::Dev { .. }
            | Cmd::TouchTest { .. }
            | Cmd::Pattern { .. }
            | Cmd::FlashBoot { .. }
            | Cmd::Restore { .. }
            | Cmd::Backup { .. }
            | Cmd::LoadUrl { .. }
            | Cmd::Screen { .. }
            | Cmd::Fel { .. }
            | Cmd::Card { .. }
    ) {
        lock::check()?;
    }
    match cli.cmd {
        Cmd::Lock {
            owner,
            minutes,
            wait,
            first,
        } => lock::lock(owner.as_deref(), minutes, wait, first),
        Cmd::Unlock { owner } => lock::unlock(&owner),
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
        Cmd::Shell {
            command,
            file,
            port,
            wait,
            timeout,
        } => shell_command(command, file, port, wait, timeout),
        Cmd::Push { file, remote, wait } => {
            let data =
                std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
            shell::Shell::net(Duration::from_secs(wait))?.push(&data, &remote)?;
            println!("{} bytes to {remote}", data.len());
            Ok(())
        }
        Cmd::Kexec {
            zimage,
            dtb,
            safety,
            session,
        } => kexec::run(&kexec::Kexec {
            zimage: &zimage,
            dtb: &dtb,
            safety,
            session,
        }),
        Cmd::Decompile {
            file,
            function,
            with,
        } => container::decompile(&file, &function, with),
        Cmd::Download { url, out, sha256 } => {
            download::run(&url, out.as_deref(), sha256.as_deref())
        }
        Cmd::Boot { dir, serial } => boot(&dir, serial),
        Cmd::Dev { dir } => dev(&dir),
        Cmd::Card { dir, yes } => card(&dir, yes),
        Cmd::Check { dir } => {
            let status = in_build_container(&dir, &[], "check.sh")?;
            if status != 0 {
                return Err(Exit(status).into());
            }
            Ok(())
        }
        Cmd::TouchTest { port, seconds, out } => touch::run(&touch::TouchTest {
            port,
            seconds,
            out: out.unwrap_or_else(|| std::env::temp_dir().join("tablet-revive-touch.od")),
        }),
        Cmd::Pattern { cycle } => pattern::run(cycle),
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
    Err(Exit(2).into())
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

//! tablet-revive: cross-platform helpers for reviving old Android tablets.
//! What differs between tablets comes from `devices/<vendor>-<model>/device.toml` (`profile.rs`);
//! each device's `manual-steps.md` has the steps that need a person.

mod backup;
mod bootpack;
mod bootpatch;
mod container;
mod device;
mod download;
mod fel;
mod fully;
mod hands;
mod kexec;
mod kosym;
mod lock;
mod msys;
mod pattern;
mod profile;
mod ramboot;
mod ramroot;
mod scrub;
mod shell;
mod timing;
mod touch;
mod wifi;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use nusb::MaybeFuture;

use crate::profile::{Profile, Usb, UsbId};

#[derive(Parser)]
#[command(about = "Helpers for reviving old Android tablets")]
struct Cli {
    /// The device's folder (devices/<vendor>-<model>), for commands that need to know the tablet
    #[arg(long, global = true, env = "TABLET_DEVICE")]
    device: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print the USB ids the device shows in each state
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
    /// Save a data symbol (such as a firmware array) from a 32-bit ELF file, e.g. a kernel module, as a file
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
        /// The mainline folder, with docker.sh and build.sh (default: the device's mainline/)
        dir: Option<PathBuf>,
        /// adb serial, to leave Android (default: the only USB device)
        #[arg(long)]
        serial: Option<String>,
        /// Start the system on the SD card instead of staying in RAM
        #[arg(long)]
        card: bool,
        /// Start the root on internal storage instead (a squashfs on Android's cache partition)
        #[arg(long, conflicts_with = "card")]
        nand: bool,
        /// Build what goes into the `boot` partition: until its system is up, a reset ends in
        /// fastboot. Pack out/kernel-stub.bin with `pack-boot` to flash it
        #[arg(long, requires = "nand")]
        fallback: bool,
        /// Run this kernel (start stub and zImage-dtb) as it is, without building or waiting for it
        #[arg(long, conflicts_with_all = ["card", "nand", "ram", "dir"])]
        kernel: Option<PathBuf>,
        /// Start postmarketOS with Cheip OS from RAM, for a tablet without a card: builds its
        /// image as `card --cheip` does, copies it into compressed RAM and switches to it.
        /// Nothing done there survives a reboot
        #[arg(long, conflicts_with_all = ["card", "nand"])]
        ram: bool,
    },
    /// Rebuild the test kernel in Docker and start it on the running one (kexec)
    Dev {
        /// The mainline folder, with docker.sh and build.sh (default: the device's mainline/)
        dir: Option<PathBuf>,
        /// Start the system on the SD card instead of staying in RAM
        #[arg(long)]
        card: bool,
    },
    /// Build the SD card's system (Alpine, or with --cheip postmarketOS and Cheip OS) and write it
    /// to the card (erases it)
    Card {
        dir: Option<PathBuf>,
        /// postmarketOS with the Cheip OS shell (cheip/), in place of Alpine
        #[arg(long)]
        cheip: bool,
        /// The card gets erased: the user said so
        #[arg(long)]
        yes: bool,
    },
    /// Find what a driver takes over from the bootloader or Android: boot with the registers of
    /// scrub/registers.txt at their reset values and halve until what the check needs is left
    Scrub {
        /// The mainline folder, with scrub/registers.txt (default: the device's mainline/)
        dir: Option<PathBuf>,
        /// Script run on the test kernel, exit 0 means the feature works; without it, only list
        /// what Linux inherits
        #[arg(long)]
        check: Option<PathBuf>,
        /// FILE=/path on the tablet, copied before the check; FILE may name one the build made
        #[arg(long, value_name = "FILE=/PATH")]
        push: Vec<String>,
        /// Boot this device tree instead of the build's (a file, or one the build made)
        #[arg(long)]
        dtb: Option<String>,
        /// Leave this register as it is (repeatable)
        #[arg(long)]
        skip: Vec<String>,
        /// adb serial, to leave Android (default: the only USB device)
        #[arg(long)]
        serial: Option<String>,
    },
    /// Bring the tablet back to Android (from the test kernel or fastboot) and wait until it booted
    Android {
        /// adb serial (default: the only USB device)
        #[arg(long)]
        serial: Option<String>,
    },
    /// Put an instruction on the tablet's screen (test kernel) and wait until the person does it
    Ask {
        /// What to do, such as "Press the power button once"
        message: String,
        /// What ends the wait
        #[arg(long, value_enum, default_value_t = hands::Until::Touch)]
        until: hands::Until,
        /// Give up after this many seconds (exit status 2)
        #[arg(long, default_value_t = 120)]
        timeout: u64,
    },
    /// Run the kernel's own review checks on the patches (checkpatch, device tree schemas)
    Check { dir: Option<PathBuf> },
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
        /// Run this command while holding the tablet, and unlock when it ends, however it ends
        #[arg(last = true, requires = "owner")]
        command: Vec<String>,
    },
    /// Let go of the tablet
    Unlock { owner: String },
    /// Join your Wi-Fi from the test kernel (load its driver first) or the card's system
    WifiJoin {
        /// The mainline folder, with wifi/join.sh (default: the device's mainline/)
        dir: Option<PathBuf>,
        /// Only ask, and save the result to this file: no tablet needed
        #[arg(long, conflicts_with = "conf")]
        save: Option<PathBuf>,
        /// Use a file made with --save instead of asking
        #[arg(long)]
        conf: Option<PathBuf>,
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
        /// The image holds a mainline kernel built with `boot --nand --fallback`: wait for
        /// its system to come up instead of Android, and put the rollback image back if it ends
        /// in fastboot
        #[arg(long)]
        mainline: bool,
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

/// A file of the build's output folder (`$HOME/<work>/out` on the Linux side), as a host path.
fn built(device: &Profile, name: &str) -> Result<PathBuf> {
    let home = container::linux_output("printenv", &["HOME"])?;
    let (_, work) = device.mainline()?.work();
    let path = format!("{home}/{work}/out/{name}");
    Ok(if cfg!(windows) {
        container::linux_output("wslpath", &["-w", &path])?.into()
    } else {
        path.into()
    })
}

fn build(device: &Profile, dir: &Path, env: &[&str], script: &str) -> Result<()> {
    if in_build_container(device, dir, env, script)? != 0 {
        bail!("{script} failed");
    }
    Ok(())
}

/// Whether the test init hands over to the system on the SD card, as `build.sh` reads it.
fn card_root(card: bool) -> &'static str {
    if card { "CARD_ROOT=1" } else { "CARD_ROOT=0" }
}

/// The root the system runs from; none of them: the test system.
#[derive(Clone, Copy)]
struct Root {
    card: bool,
    nand: bool,
    ram: bool,
}

/// Runs an already built kernel from RAM, for one that may not come up (the fallback's proof).
fn boot_kernel(device: &Profile, kernel: &Path, serial: Option<String>) -> Result<()> {
    let soc = *device.soc()?;
    ramboot::to_fastboot(device, serial.as_deref())?;
    ramboot::boot(kernel, soc.kernel_load)?;
    println!("started; follow the tablet with `tablet-revive watch`");
    Ok(())
}

fn boot(
    device: &Profile,
    dir: &Path,
    serial: Option<String>,
    root: Root,
    fallback: bool,
) -> Result<()> {
    let mainline = device.mainline()?;
    let soc = *device.soc()?;
    // first: it takes minutes, and it builds the kernel without the next step's settings
    let system = root
        .ram
        .then(|| system_image(device, dir, true))
        .transpose()?;
    let nand_root = if root.nand {
        "NAND_ROOT=1"
    } else {
        "NAND_ROOT=0"
    };
    timing::step("build", || {
        build(
            device,
            dir,
            &["BOOT_SECONDS=100000", card_root(root.card), nand_root],
            "build.sh",
        )
    })?;
    // a flashed kernel has 5 minutes to get its system up and keep it up for one, then a reset
    // (to fastboot)
    let stub: &[&str] = if fallback {
        &["WATCH_SECONDS=300", "FASTBOOT_ON_RESET=1"]
    } else {
        &["WATCH_SECONDS=2700"]
    };
    timing::step("start stub", || build(device, dir, stub, "stub/build.sh"))?;
    let kernel = built(device, "kernel-stub.bin")?;
    lock::check()?; // the builds took minutes
    timing::step("to the bootloader", || {
        ramboot::to_fastboot(device, serial.as_deref())
    })?;
    let mut shell = timing::step("boot from RAM", || {
        ramboot::boot(&kernel, soc.kernel_load)?;
        // the network, not the serial port: with a system on the card the port is there long
        // before its login
        shell::Shell::net(Duration::from_secs(120))
    })?;
    let (release, _) = shell.run("uname -r", Duration::from_secs(30))?;
    println!("test kernel {} is up", release.trim());
    if let Some(path) = system {
        let image = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        timing::step("system into RAM", || {
            ramroot::start(shell, &image, &mainline.root_marker)
        })?;
        println!("Cheip OS is up from RAM: nothing done there survives a reboot");
    }
    Ok(())
}

struct ScrubArgs {
    check: Option<PathBuf>,
    push: Vec<String>,
    dtb: Option<String>,
    skip: Vec<String>,
    serial: Option<String>,
}

fn scrub(device: &Profile, dir: &Path, args: ScrubArgs) -> Result<()> {
    let mainline = device.mainline()?;
    timing::step("build", || {
        build(
            device,
            dir,
            &["BOOT_SECONDS=100000", card_root(false)],
            "build.sh",
        )
    })?;
    // a kernel that loses its network would otherwise sit there for the whole session
    timing::step("start stub", || {
        build(device, dir, &["WATCH_SECONDS=240"], "stub/build.sh")
    })?;
    lock::check()?; // the builds took minutes
    // a file as given, else one the build made
    let file = |name: &str| -> Result<PathBuf> {
        if Path::new(name).is_file() {
            Ok(name.into())
        } else {
            built(device, name)
        }
    };
    let push = args
        .push
        .iter()
        .map(|p| {
            let (local, remote) = p.rsplit_once('=').context("--push FILE=/path")?;
            Ok((file(local)?, msys::unmangle(remote.to_string())))
        })
        .collect::<Result<Vec<_>>>()?;
    let check = args
        .check
        .map(|c| if c.is_file() { c } else { dir.join(c) });
    scrub::run(&scrub::Scrub {
        device,
        serial: args.serial.as_deref(),
        registers: &dir.join("scrub/registers.txt"),
        stub: &built(device, "kernel-stub.bin")?,
        zimage: &built(device, "zImage")?,
        // without --dtb the built one, whatever a file of that name here holds
        dtb: &match args.dtb.as_deref() {
            Some(name) => file(name)?,
            None => built(device, &mainline.dtb)?,
        },
        check: check.as_deref(),
        push: &push,
        skip: &args.skip,
    })
}

fn card(device: &Profile, dir: &Path, cheip: bool, yes: bool) -> Result<()> {
    if !yes {
        bail!("this erases the SD card in the tablet: pass --yes once the user agreed");
    }
    let mainline = device.mainline()?;
    let path = system_image(device, dir, cheip)?;
    let image = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    lock::check()?; // the build took minutes
    let mut shell = shell::Shell::net(Duration::from_secs(10))?;
    let test = format!("test -f {}", mainline.root_marker);
    let (_, on_card) = shell.run(&test, Duration::from_secs(20))?;
    if on_card == 0 {
        bail!("the tablet runs from the card or from RAM: run plain `boot` first");
    }
    timing::step("write the card and check it", || {
        shell.write_image(&image, &mainline.sd_card)
    })?;
    println!("{} MB on the card", image.len() / 1_000_000);
    Ok(())
}

/// Builds the disk image of a system (Alpine, or postmarketOS with Cheip OS) and returns its path.
fn system_image(device: &Profile, dir: &Path, cheip: bool) -> Result<PathBuf> {
    // the build script and the image it leaves in the output folder
    let (script, image) = if cheip {
        ("cheip/build.sh", "cheip/disk.img")
    } else {
        ("rootfs/build.sh", "card/disk.img")
    };
    let (var, work) = device.mainline()?.work();
    let script = dir.join(script);
    timing::step("system image", || {
        let status = container::linux("env")
            .arg(format!("{var}={work}"))
            .args(["bash", &container::guest_path(&script)?])
            .status()?;
        if !status.success() {
            bail!("{} failed", script.display());
        }
        Ok(())
    })?;
    built(device, image)
}

/// Runs a script of the mainline folder in the build container; returns its exit status.
fn in_build_container(device: &Profile, dir: &Path, env: &[&str], script: &str) -> Result<i32> {
    let (var, work) = device.mainline()?.work();
    let runner = dir.join("docker.sh");
    if !runner.is_file() {
        bail!(
            "{} is not there: give the device's mainline folder",
            runner.display()
        );
    }
    let status = container::linux("env")
        .arg(format!("{var}={work}"))
        .args(env)
        .args(["bash", &container::guest_path(&runner)?, "bash", script])
        .status()?;
    Ok(status.code().unwrap_or(1))
}

fn dev(device: &Profile, dir: &Path, card: bool) -> Result<()> {
    let mainline = device.mainline()?;
    timing::step("build", || {
        build(
            device,
            dir,
            &["BOOT_SECONDS=100000", card_root(card)],
            "build.sh",
        )
    })?;
    lock::check()?; // the build took minutes
    kexec::run(&kexec::Kexec {
        zimage: &built(device, "zImage")?,
        dtb: &built(device, &mainline.dtb)?,
        safety: 90,
        session: 2700,
        mailbox: mainline.mailbox,
        root_marker: &mainline.root_marker,
    })
}

/// Names of the states the tablet shows on USB now; "none" if it is not there.
pub(crate) fn current_states(usb: &Usb) -> Result<BTreeSet<String>> {
    let states = usb.states();
    let mut found = BTreeSet::new();
    for dev in nusb::list_devices().wait()? {
        let id = UsbId(dev.vendor_id(), dev.product_id());
        if let Some((_, name, _)) = states.iter().find(|s| s.0 == id) {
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
            | Cmd::Scrub { .. }
            | Cmd::WifiJoin { save: None, .. }
            | Cmd::Android { .. }
            | Cmd::Ask { .. }
    ) {
        lock::check()?;
    }
    let device = cli.device;
    // only the commands that need to know the tablet read its file
    let profile = |near: Option<&Path>| {
        profile::load(device.as_deref(), near.unwrap_or_else(|| Path::new(".")))
    };
    // the mainline folder: the given one, else the one you are in, else the device's
    let mainline_dir = |dir: Option<PathBuf>| -> Result<(Profile, PathBuf)> {
        let dir = dir.or_else(|| Path::new("docker.sh").is_file().then(|| ".".into()));
        let p = profile(dir.as_deref())?;
        let dir = dir.unwrap_or_else(|| p.dir.join("mainline"));
        p.owns(&dir)?;
        eprintln!("{}: {}", p.name, dir.display());
        Ok((p, dir))
    };
    match cli.cmd {
        Cmd::Lock {
            owner,
            minutes,
            wait,
            first,
            command,
        } => match owner {
            Some(owner) if !command.is_empty() => {
                match lock::hold(&owner, minutes, wait, first, &command)? {
                    0 => Ok(()),
                    status => Err(Exit(status).into()),
                }
            }
            _ => lock::lock(owner.as_deref(), minutes, wait, first),
        },
        Cmd::Unlock { owner } => lock::unlock(&owner),
        Cmd::WifiJoin { dir, save, conf } => {
            // --save only asks and writes a file: it needs no device
            let dir = match save {
                Some(_) => PathBuf::new(),
                None => mainline_dir(dir)?.1,
            };
            match wifi::join(&dir, save.as_deref(), conf.as_deref())? {
                0 => Ok(()),
                status => Err(Exit(status).into()),
            }
        }
        Cmd::States => {
            for (UsbId(v, p), name, what) in profile(None)?.usb.states() {
                println!("{v:04x}:{p:04x}  {name:<11} {what}");
            }
            Ok(())
        }
        Cmd::Watch { until, timeout } => watch(&profile(None)?, until, timeout),
        Cmd::BootPatch {
            input,
            output,
            kernel_base,
            patches,
        } => boot_patch(input, output, kernel_base, patches),
        Cmd::Fel { cmd } => fel::run(cmd, || Ok(*profile(None)?.soc()?)),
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
            serial: Some(&device::usb_serial(serial.as_deref())?),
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
            serial: Some(&device::usb_serial(serial.as_deref())?),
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
            serial: Some(&device::usb_serial(serial.as_deref())?),
            package: &package,
            target: target.map(msys::unmangle).as_deref(),
        }),
        Cmd::Screen { serial, out } => {
            device::screen(Some(&device::usb_serial(serial.as_deref())?), &out)
        }
        Cmd::Shell {
            command,
            file,
            port,
            wait,
            timeout,
        } => shell_command(command.map(msys::unmangle), file, port, wait, timeout),
        Cmd::Push { file, remote, wait } => {
            let remote = msys::unmangle(remote);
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
        } => {
            let p = profile(None)?;
            let mainline = p.mainline()?;
            kexec::run(&kexec::Kexec {
                zimage: &zimage,
                dtb: &dtb,
                safety,
                session,
                mailbox: mainline.mailbox,
                root_marker: &mainline.root_marker,
            })
        }
        Cmd::Decompile {
            file,
            function,
            with,
        } => container::decompile(&file, &function, with),
        Cmd::Download { url, out, sha256 } => {
            download::run(&url, out.as_deref(), sha256.as_deref())
        }
        Cmd::Boot {
            serial,
            kernel: Some(kernel),
            ..
        } => boot_kernel(&profile(None)?, &kernel, serial),
        Cmd::Boot {
            dir,
            serial,
            card,
            nand,
            fallback,
            ram,
            kernel: None,
        } => {
            let (p, dir) = mainline_dir(dir)?;
            boot(&p, &dir, serial, Root { card, nand, ram }, fallback)
        }
        Cmd::Dev { dir, card } => {
            let (p, dir) = mainline_dir(dir)?;
            dev(&p, &dir, card)
        }
        Cmd::Scrub {
            dir,
            check,
            push,
            dtb,
            skip,
            serial,
        } => {
            let (p, dir) = mainline_dir(dir)?;
            let args = ScrubArgs {
                check,
                push,
                dtb,
                skip,
                serial,
            };
            scrub(&p, &dir, args)
        }
        Cmd::Android { serial } => device::android(&profile(None)?.usb, serial.as_deref()),
        Cmd::Ask {
            message,
            until,
            timeout,
        } => match hands::ask(&message, until, timeout)? {
            true => Ok(()),
            false => Err(Exit(2).into()),
        },
        Cmd::Card { dir, cheip, yes } => {
            let (p, dir) = mainline_dir(dir)?;
            card(&p, &dir, cheip, yes)
        }
        Cmd::Check { dir } => {
            let (p, dir) = mainline_dir(dir)?;
            let status = in_build_container(&p, &dir, &[], "check.sh")?;
            if status != 0 {
                return Err(Exit(status).into());
            }
            Ok(())
        }
        Cmd::TouchTest { port, seconds, out } => {
            let p = profile(None)?;
            touch::run(&touch::TouchTest {
                port,
                seconds,
                out: out.unwrap_or_else(|| std::env::temp_dir().join("tablet-revive-touch.od")),
                irq_names: &p.mainline()?.touch_irq,
            })
        }
        Cmd::Pattern { cycle } => pattern::run(cycle),
        Cmd::FlashBoot {
            image,
            rollback,
            partition,
            serial,
            min_battery,
            mainline,
            dry_run,
            yes,
        } => device::flash_boot(&device::FlashBoot {
            device: &profile(None)?,
            serial: serial.as_deref(),
            image: &image,
            rollback: &rollback,
            partition: &partition,
            min_battery,
            mainline,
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

fn watch(device: &Profile, until: Option<String>, timeout: u64) -> Result<()> {
    if let Some(u) = &until
        && !device.usb.states().iter().any(|s| s.1 == u)
    {
        bail!("unknown state {u:?}; run `tablet-revive states`");
    }
    let start = Instant::now();
    let mut last: Option<BTreeSet<String>> = None;
    let mut detector = LoopDetector::default();
    while start.elapsed() < Duration::from_secs(timeout) {
        let now = current_states(&device.usb)?;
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
                    "          boot loop suspected: {}, then flash the stock boot image back",
                    device.fastboot_keys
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

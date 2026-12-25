//! Find what a driver takes over from the bootloader or Android without saying so. The start stub
//! writes reset values over the registers of a list (`mainline/scrub/registers.txt`) before Linux
//! starts and keeps what they held; a check then runs on the test kernel, and the set of reset
//! registers is halved (delta debugging) until only what the feature needs is left.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};

use crate::profile::Profile;
use crate::shell::Shell;
use crate::{current_states, device, kexec, ramboot, timing};

/// The start stub's size; its last word is where it looks for the table.
const STUB: usize = 1024;
const TABLE_AT: usize = STUB - 4;

#[derive(Debug, PartialEq)]
struct Reg {
    name: String,
    addr: u32,
    reset: u32,
    /// The bits to reset; the others stay
    mask: u32,
    /// Survives a reset (the RTC): written back whenever it is not being scrubbed
    keep: bool,
}

impl Reg {
    fn differs(&self, held: u32) -> bool {
        held & self.mask != self.reset & self.mask
    }
}

/// `name address reset [mask] [keep]` per line, `#` starts a comment.
fn parse(text: &str) -> Result<Vec<Reg>> {
    let hex = |word: Option<&str>| u32::from_str_radix(word?.strip_prefix("0x")?, 16).ok();
    let mut regs: Vec<Reg> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut words = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_whitespace();
        let Some(name) = words.next() else { continue };
        let at = || format!("line {}: want name address reset [mask] [keep]", n + 1);
        let addr = hex(words.next()).with_context(at)?;
        let reset = hex(words.next()).with_context(at)?;
        let (mut mask, mut keep) = (u32::MAX, false);
        for word in words {
            match word {
                "keep" => keep = true,
                _ => mask = hex(Some(word)).with_context(at)?,
            }
        }
        ensure!(addr % 4 == 0, "line {}: {addr:#x} is not a word", n + 1);
        ensure!(
            regs.iter().all(|r| r.name != name && r.addr != addr),
            "line {}: {name} or {addr:#010x} is there twice",
            n + 1
        );
        regs.push(Reg {
            name: name.into(),
            addr,
            reset,
            mask,
            keep,
        });
    }
    ensure!(!regs.is_empty(), "no registers");
    Ok(regs)
}

/// The boot image: the stub, the kernel with its device tree, and the stub's table (a nonce, a
/// count, then address, mask and value for each), whose offset goes into the stub.
fn image(
    stub: &[u8],
    zimage: &[u8],
    dtb: &[u8],
    nonce: u32,
    writes: &[[u32; 3]],
) -> Result<Vec<u8>> {
    ensure!(
        stub.len() >= STUB && stub[TABLE_AT..STUB] == [0; 4],
        "this start stub has no place for a table"
    );
    let mut img = [&stub[..STUB], zimage, dtb].concat();
    // the stub reads words with the MMU off
    img.resize(img.len().next_multiple_of(4), 0);
    let at = u32::try_from(img.len())?;
    img[TABLE_AT..STUB].copy_from_slice(&at.to_le_bytes());
    let head = [nonce, u32::try_from(writes.len())?];
    for word in head.iter().chain(writes.iter().flatten()) {
        img.extend_from_slice(&word.to_le_bytes());
    }
    Ok(img)
}

/// Delta debugging (Zeller and Hildebrandt, 2002): a smallest part of `set` for which `fails` still
/// holds, such that no single part left out keeps it failing. `fails(set)` must hold.
fn ddmin(
    mut set: Vec<usize>,
    mut fails: impl FnMut(&[usize]) -> Result<bool>,
) -> Result<Vec<usize>> {
    let mut parts = 2;
    'smaller: while set.len() > 1 {
        let chunks: Vec<Vec<usize>> = set
            .chunks(set.len().div_ceil(parts))
            .map(<[_]>::to_vec)
            .collect();
        for chunk in &chunks {
            if fails(chunk)? {
                (set, parts) = (chunk.clone(), 2);
                continue 'smaller;
            }
        }
        // with two parts, what is left without one is the other one
        if chunks.len() > 2 {
            for chunk in &chunks {
                let rest: Vec<usize> = set.iter().filter(|i| !chunk.contains(i)).copied().collect();
                if fails(&rest)? {
                    (set, parts) = (rest, (parts - 1).max(2));
                    continue 'smaller;
                }
            }
        }
        if parts >= set.len() {
            break;
        }
        parts = (parts * 2).min(set.len());
    }
    Ok(set)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Outcome {
    Works,
    Broken,
    NoBoot,
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Outcome::Works => "works",
            Outcome::Broken => "BROKEN",
            Outcome::NoBoot => "DID NOT BOOT",
        })
    }
}

pub struct Scrub<'a> {
    pub device: &'a Profile,
    pub serial: Option<&'a str>,
    pub registers: &'a Path,
    /// The start stub with the normal kernel behind it: only the stub is used
    pub stub: &'a Path,
    pub zimage: &'a Path,
    pub dtb: &'a Path,
    /// Run on the test kernel: exit 0 means the feature works. Without it, only the audit
    pub check: Option<&'a Path>,
    /// Files to copy to the tablet before the check: host file, tablet path
    pub push: &'a [(PathBuf, String)],
    /// Registers to leave as they are, by name
    pub skip: &'a [String],
}

/// What the stub writes in one round: reset values into `scrubbed` (indices into `regs`), the saved
/// values back into the other kept registers, and nothing (mask 0, only read) elsewhere.
fn writes(regs: &[Reg], scrubbed: &[usize], originals: &BTreeMap<u32, u32>) -> Vec<[u32; 3]> {
    regs.iter()
        .enumerate()
        .map(|(i, r)| match originals.get(&r.addr) {
            _ if scrubbed.contains(&i) => [r.addr, r.mask, r.reset],
            Some(&old) => [r.addr, r.mask, old],
            None => [r.addr, 0, 0],
        })
        .collect()
}

/// Whether `part` breaks the check or the boot. A check can fail by chance (the XR829 sometimes
/// misses its start), so a failure counts only if a second boot fails too: a single miss on a set
/// without the culprit would send `ddmin` through all of its subsets.
fn fails(
    seen: &mut HashMap<Vec<usize>, Outcome>,
    boot: &mut impl FnMut(&[usize]) -> Result<Outcome>,
    part: &[usize],
) -> Result<bool> {
    let outcome = match seen.get(part) {
        Some(&outcome) => outcome,
        None => {
            let mut outcome = boot(part)?;
            if outcome != Outcome::Works {
                outcome = boot(part)?;
            }
            seen.insert(part.to_vec(), outcome);
            outcome
        }
    };
    Ok(outcome != Outcome::Works)
}

/// Names what in `set` breaks the check or the boot: each group `ddmin` finds goes to `report` and
/// is left out, until the rest works or nothing is left. Returns that rest.
fn culprits(
    mut set: Vec<usize>,
    mut boot: impl FnMut(&[usize]) -> Result<Outcome>,
    mut report: impl FnMut(&[usize], Outcome),
) -> Result<Vec<usize>> {
    let mut seen = HashMap::new();
    while !set.is_empty() && fails(&mut seen, &mut boot, &set)? {
        let found = ddmin(set.clone(), |part| fails(&mut seen, &mut boot, part))?;
        report(&found, seen[&found]);
        set.retain(|i| !found.contains(i));
    }
    Ok(set)
}

struct Bench<'a> {
    s: &'a Scrub<'a>,
    regs: Vec<Reg>,
    stub: Vec<u8>,
    zimage: Vec<u8>,
    dtb: Vec<u8>,
    check: Option<String>,
    push: Vec<(Vec<u8>, String)>,
    /// What the kept registers held before anything was scrubbed
    originals: BTreeMap<u32, u32>,
    /// The last round left the kept registers as they were
    restored: bool,
    rounds: u32,
}

/// Where a run keeps the kept registers' old values until they are back, in case it is killed.
fn originals_file() -> PathBuf {
    std::env::temp_dir().join("tablet-revive-scrub-originals")
}

/// Waits for the test kernel's shell; `None` when the tablet comes back as something else first
/// (the watchdog or the deadline reset it) or stays silent.
fn test_shell(device: &Profile) -> Result<Option<Shell>> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(150) {
        if let Ok(shell) = Shell::net(Duration::ZERO) {
            return Ok(Some(shell));
        }
        let states = current_states(&device.usb)?;
        // the bootloader's own USB device takes a moment to go
        if start.elapsed() > Duration::from_secs(20)
            && (states.contains("android") || states.contains("fastboot"))
        {
            break;
        }
        sleep(Duration::from_millis(500));
    }
    Ok(None)
}

/// Starts the test kernel in `image` from wherever the tablet is; `None` when it does not come up.
fn start(device: &Profile, serial: Option<&str>, image: &Path) -> Result<Option<Shell>> {
    ramboot::to_fastboot(device, serial)?;
    ramboot::boot(image, device.soc()?.kernel_load)?;
    test_shell(device)
}

/// Reads the stub's snapshot, at the start of the RAM the test kernel leaves alone (8 KiB, with the
/// deadline's mailbox at its end).
fn snapshot(shell: &mut Shell, mailbox: u32, nonce: u32, count: usize) -> Result<Vec<u32>> {
    let at = mailbox & !0x1fff;
    let script = format!(
        "i=0; while [ $i -lt {} ]; do devmem $(({at:#x} + 4 * i)); i=$((i + 1)); done",
        count + 2
    );
    let (out, status) = shell.run(&script, Duration::from_secs(60))?;
    let words: Vec<u32> = out
        .lines()
        .filter_map(|l| u32::from_str_radix(l.trim().strip_prefix("0x")?, 16).ok())
        .collect();
    ensure!(
        status == 0 && words.len() == count + 2 && words[..2] == [nonce, count as u32],
        "the start stub did not run this round's table: {out}"
    );
    Ok(words[2..].to_vec())
}

impl Bench<'_> {
    /// One boot with `scrubbed` (indices into the list) at their reset values, and the check.
    fn round(&mut self, scrubbed: &[usize]) -> Result<(Outcome, Vec<u32>)> {
        let device = self.s.device;
        let mailbox = device.mainline()?.mailbox;
        self.rounds += 1;
        let writes = writes(&self.regs, scrubbed, &self.originals);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos() ^ self.rounds);
        let file = std::env::temp_dir().join("tablet-revive-scrub.bin");
        std::fs::write(
            &file,
            image(&self.stub, &self.zimage, &self.dtb, nonce, &writes)?,
        )?;
        // until the shell confirms it; without saved values, nothing has been written yet
        self.restored = self.originals.is_empty();
        let shell = match start(device, self.s.serial, &file) {
            Ok(shell) => shell,
            // once more, so that one USB hiccup does not cost the whole search
            Err(e) => {
                println!("  {e:#}: trying that boot again");
                self.recover()?;
                start(device, self.s.serial, &file)?
            }
        };
        let Some(mut shell) = shell else {
            println!("  no test kernel: waiting for Android");
            self.recover()?;
            return Ok((Outcome::NoBoot, Vec::new()));
        };
        // long enough for the check, short enough that a stuck one ends by itself
        let armed = shell.run(&kexec::arm(mailbox, 900), Duration::from_secs(30));
        let held = match armed.and_then(|_| snapshot(&mut shell, mailbox, nonce, self.regs.len())) {
            Ok(held) => held,
            // the first round scrubs nothing, so there it is this tool or the stub that is wrong
            Err(e) if self.rounds == 1 => return Err(e),
            Err(e) => {
                println!("  the test kernel died: {e:#}");
                self.recover()?;
                return Ok((Outcome::NoBoot, Vec::new()));
            }
        };
        let mut lost = false;
        let outcome = match &self.check {
            None => Outcome::Works,
            Some(script) => match check(&mut shell, &self.push, script) {
                Ok((out, status)) => {
                    println!("  check: {}", out.trim().lines().last().unwrap_or_default());
                    if status == 0 {
                        Outcome::Works
                    } else {
                        Outcome::Broken
                    }
                }
                Err(e) => {
                    println!("  check: {e:#}");
                    lost = true;
                    Outcome::Broken
                }
            },
        };
        // at once, so that whatever happens next they are as they were
        let back: Vec<String> = self
            .originals
            .iter()
            .map(|(addr, old)| format!("devmem {addr:#x} 32 {old:#x}"))
            .collect();
        self.restored = back.is_empty()
            || shell
                .run(&back.join(" && "), Duration::from_secs(30))
                .is_ok_and(|(_, status)| status == 0);
        // the check took the tablet or the link down: the next round needs it back
        if lost || !self.restored {
            self.recover()?;
        }
        Ok((outcome, held))
    }

    /// Gets the tablet back to Android after a round that lost it. A hung test kernel is reset by
    /// its deadline, 900 s at most after its shell came up.
    fn recover(&self) -> Result<()> {
        let start = Instant::now();
        loop {
            match device::android(&self.s.device.usb, self.s.serial) {
                Ok(()) => return Ok(()),
                Err(e) if start.elapsed() > Duration::from_secs(16 * 60) => return Err(e),
                Err(e) => println!("  {e:#}: waiting for the test kernel's deadline"),
            }
            sleep(Duration::from_secs(30));
        }
    }

    fn names(&self, set: &[usize]) -> String {
        set.iter()
            .map(|&i| self.regs[i].name.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The first round changes nothing: what Linux inherits, and whether the feature works.
    fn audit(&mut self) -> Result<(Outcome, Vec<u32>, Vec<usize>)> {
        println!("round 1: nothing scrubbed");
        let (outcome, held) = self.round(&[])?;
        ensure!(
            outcome != Outcome::NoBoot,
            "the test kernel does not come up even with nothing scrubbed"
        );
        println!("  {outcome}");
        if self.originals.is_empty() {
            self.originals = (self.regs.iter().zip(&held))
                .filter(|(r, _)| r.keep)
                .map(|(r, &v)| (r.addr, v))
                .collect();
            let text: String = self
                .originals
                .iter()
                .map(|(a, v)| format!("{a:#x} {v:#x}\n"))
                .collect();
            std::fs::write(originals_file(), text).context("saving the kept registers")?;
        }
        // a run that was killed may have left them at reset: what counts is what they held before
        let held: Vec<u32> = (self.regs.iter().zip(held))
            .map(|(r, v)| self.originals.get(&r.addr).copied().unwrap_or(v))
            .collect();
        let differ: Vec<usize> = (0..self.regs.len())
            .filter(|&i| self.regs[i].differs(held[i]))
            .collect();
        println!(
            "\n{} of {} registers are not at their reset value when Linux starts:",
            differ.len(),
            self.regs.len()
        );
        println!(
            "  {:<18} {:<10}  {:<10}  reset",
            "register", "address", "holds"
        );
        for &i in &differ {
            let r = &self.regs[i];
            println!(
                "  {:<18} {:#010x}  {:#010x}  {:#010x}",
                r.name, r.addr, held[i], r.reset
            );
        }
        println!();
        Ok((outcome, held, differ))
    }

    /// One boot of the search.
    fn trial(&mut self, part: &[usize]) -> Result<Outcome> {
        println!(
            "round {}: scrubbing {}: {}",
            self.rounds + 1,
            part.len(),
            self.names(part)
        );
        let (outcome, _) = self.round(part)?;
        println!("  {outcome}");
        Ok(outcome)
    }

    fn search(&mut self) -> Result<()> {
        let (mut baseline, held, differ) = self.audit()?;
        if self.check.is_none() {
            return Ok(());
        }
        // a check can fail by chance: once more before giving up
        if baseline != Outcome::Works {
            baseline = self.trial(&[])?;
        }
        ensure!(
            baseline == Outcome::Works,
            "the check fails with nothing scrubbed: nothing to search for"
        );
        let set: Vec<usize> = differ
            .into_iter()
            .filter(|&i| !self.s.skip.contains(&self.regs[i].name))
            .collect();
        ensure!(!set.is_empty(), "nothing is left to scrub");
        let lines: Vec<String> = (self.regs.iter().zip(&held))
            .map(|(r, held)| {
                format!(
                    "  {} {:#010x}: held {held:#010x}, reset {:#010x}",
                    r.name, r.addr, r.reset
                )
            })
            .collect();
        let (mut reported, mut to_boot) = (false, Vec::new());
        let rest = culprits(
            set,
            |part| self.trial(part),
            |found, what| {
                reported = true;
                let which = if found.len() == 1 {
                    "this register"
                } else {
                    "these together"
                };
                println!("\n{which} at reset: {what}");
                for &i in found {
                    println!("{}", lines[i]);
                }
                // a boot that needs them hides what the feature needs: the rest is searched alone
                if what == Outcome::NoBoot {
                    to_boot.extend_from_slice(found);
                }
                println!();
            },
        )?;
        println!(
            "{}",
            match (reported, rest.is_empty()) {
                (false, _) => "with all of them at reset it works: nothing inherited matters here",
                (true, false) => "everything else at reset works",
                (true, true) => "nothing else differs from reset",
            }
        );
        if !to_boot.is_empty() {
            println!(
                "not tried with the feature, as the kernel needs them to boot: {}",
                self.names(&to_boot)
            );
        }
        Ok(())
    }
}

/// The files and the script on the tablet; its output and exit status.
fn check(shell: &mut Shell, push: &[(Vec<u8>, String)], script: &str) -> Result<(String, i32)> {
    for (data, remote) in push {
        shell.push(data, remote)?;
    }
    shell.run(script, Duration::from_secs(600))
}

pub fn run(s: &Scrub) -> Result<()> {
    let read = |p: &Path| std::fs::read(p).with_context(|| format!("reading {}", p.display()));
    let text = String::from_utf8(read(s.registers)?)?;
    let regs = parse(&text).with_context(|| format!("in {}", s.registers.display()))?;
    for name in s.skip {
        ensure!(
            regs.iter().any(|r| &r.name == name),
            "--skip {name}: no such register"
        );
    }
    let mut originals = BTreeMap::new();
    if let Ok(saved) = std::fs::read_to_string(originals_file()) {
        println!("an earlier run did not put the kept registers back: using the values it saved");
        for line in saved.lines() {
            let hex = |w: &str| u32::from_str_radix(w.trim_start_matches("0x"), 16);
            let (addr, value) = line.split_once(' ').context("damaged saved values")?;
            originals.insert(hex(addr)?, hex(value)?);
        }
    }
    let check = match s.check {
        Some(p) => Some(String::from_utf8(read(p)?)?),
        None => None,
    };
    let push = s
        .push
        .iter()
        .map(|(file, remote)| Ok((read(file)?, remote.clone())))
        .collect::<Result<_>>()?;
    let mut bench = Bench {
        // saved values from an earlier run are not written back yet
        restored: originals.is_empty(),
        s,
        regs,
        stub: read(s.stub)?,
        zimage: read(s.zimage)?,
        dtb: read(s.dtb)?,
        check,
        push,
        originals,
        rounds: 0,
    };
    let start = Instant::now();
    let found = bench.search();
    // leave the tablet in Android, with the kept registers as they were
    if !bench.restored && !bench.originals.is_empty() {
        println!("one more boot to put the kept registers back");
        bench.check = None;
        if let Err(e) = bench.round(&[]) {
            eprintln!("could not boot it: {e:#}");
        }
    }
    if bench.restored {
        let _ = std::fs::remove_file(originals_file());
    } else {
        eprintln!(
            "the kept registers may still be at reset; the next scrub puts them back ({})",
            originals_file().display()
        );
    }
    let back = device::android(&s.device.usb, s.serial);
    println!(
        "{} boots in {}",
        bench.rounds,
        timing::human(start.elapsed())
    );
    found?;
    if !bench.restored {
        bail!("the tablet was not left as it was");
    }
    back
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_gives_a_register() {
        let regs = parse(
            "# comment\n\nGATE 0x07000060 0x0 0x1 keep # the RTC\nUART 0x0300190c 0x0 0x1e\n",
        )
        .unwrap();
        assert_eq!(
            regs[0],
            Reg {
                name: "GATE".into(),
                addr: 0x0700_0060,
                reset: 0,
                mask: 1,
                keep: true
            }
        );
        assert!(!regs[1].keep);
        // only the masked bits count: UART0 on does not make it differ
        assert!(!regs[1].differs(1) && regs[1].differs(2));
        for bad in [
            "GATE 0x07000061 0x0",
            "GATE 7 0x0",
            "GATE 0x10",
            "A 0x10 0x0\nA 0x14 0x0",
            "",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_list_of_the_m9s_go_loads() {
        let text = include_str!("../../../devices/multilaser-m9s-go/mainline/scrub/registers.txt");
        let regs = parse(text).unwrap();
        assert!(regs.iter().any(|r| r.addr == 0x0700_0060 && r.keep));
        // nothing that resets what the test kernel's shell or the RAM run from
        for r in &regs {
            assert!(!(0x0300_1800..0x0300_1810).contains(&r.addr), "{}", r.name);
            assert!(r.addr != 0x0300_1a70, "{}", r.name);
            // nor the raw NAND's clocks and pins (port C)
            assert!(!(0x0300_1810..0x0300_1830).contains(&r.addr), "{}", r.name);
            assert!(!(0x0300_b048..0x0300_b06c).contains(&r.addr), "{}", r.name);
        }
    }

    #[test]
    fn kept_registers_get_their_old_value_back_unless_scrubbed() {
        let regs = parse("A 0x10 0x0\nK 0x14 0x0 0x1 keep\n").unwrap();
        let originals = BTreeMap::from([(0x14, 1)]);
        assert_eq!(writes(&regs, &[], &originals), [[0x10, 0, 0], [0x14, 1, 1]]);
        assert_eq!(
            writes(&regs, &[0, 1], &originals),
            [[0x10, u32::MAX, 0], [0x14, 1, 0]]
        );
    }

    #[test]
    fn a_chance_failure_is_not_reported_and_what_stops_the_boot_is_set_aside() {
        let (mut flaked, mut boots, mut found) = (false, 0, Vec::new());
        // 7 stops the kernel, 3 breaks the feature, and one boot without either fails by chance
        let rest = culprits(
            (0..10).collect(),
            |set| {
                boots += 1;
                Ok(if set.contains(&7) {
                    Outcome::NoBoot
                } else if set.contains(&3) || !std::mem::replace(&mut flaked, true) {
                    Outcome::Broken
                } else {
                    Outcome::Works
                })
            },
            |set, what| found.push((set.to_vec(), what)),
        )
        .unwrap();
        assert!(flaked);
        // failing sets boot twice; walking every subset after the miss would take far more
        assert!(boots <= 30, "{boots} boots");
        found.sort_by_key(|(set, _)| set.clone());
        assert_eq!(
            found,
            [(vec![3], Outcome::Broken), (vec![7], Outcome::NoBoot)]
        );
        assert_eq!(rest, [0, 1, 2, 4, 5, 6, 8, 9]);
    }

    #[test]
    fn the_table_follows_the_device_tree_and_the_stub_points_at_it() {
        let stub = [0u8; STUB];
        let img = image(&stub, b"zim", b"dtb", 7, &[[0x10, 1, 2]]).unwrap();
        let word = |at: usize| u32::from_le_bytes(img[at..at + 4].try_into().unwrap());
        let at = word(TABLE_AT) as usize;
        // 6 bytes of kernel, padded to a word
        assert_eq!(at, STUB + 8);
        assert_eq!(&img[STUB..STUB + 6], b"zimdtb");
        assert_eq!(
            [at, at + 4, at + 8, at + 12, at + 16].map(word),
            [7, 1, 0x10, 1, 2]
        );
        assert_eq!(img.len(), at + 20);
        let mut used = stub;
        used[TABLE_AT] = 1;
        assert!(image(&used, b"z", b"d", 0, &[]).is_err());
    }

    /// The boots `ddmin` needs when the failure appears once all of `needed` are scrubbed.
    fn search(size: usize, needed: &[usize]) -> (Vec<usize>, usize) {
        let mut boots = 0;
        let found = ddmin((0..size).collect(), |set| {
            boots += 1;
            Ok(needed.iter().all(|n| set.contains(n)))
        })
        .unwrap();
        (found, boots)
    }

    #[test]
    fn one_culprit_takes_a_few_boots() {
        for culprit in [0, 17, 30] {
            let (found, boots) = search(31, &[culprit]);
            assert_eq!(found, [culprit]);
            assert!(boots <= 10, "{boots} boots for {culprit}");
        }
    }

    #[test]
    fn two_needed_together_are_both_found() {
        assert_eq!(search(16, &[1, 14]).0, [1, 14]);
    }
}

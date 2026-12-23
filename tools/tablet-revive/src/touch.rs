//! A finger test of the touchscreen over the test kernel's serial shell: say exactly when the tablet
//! is recording, keep the raw events on the tablet, then report what the driver saw.

use std::collections::BTreeSet;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::shell::Shell;

const EV_SYN: u16 = 0;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

/// Raw events stay here on the tablet until the next run, so a failed decode can be repeated.
const RAW: &str = "/dev/ev.bin";

pub struct TouchTest<'a> {
    /// A serial port to use instead of the network or the one found by USB id
    pub port: Option<String>,
    pub seconds: u64,
    /// Where to keep the `od` dump of the events on this computer
    pub out: PathBuf,
    /// Names of the touch controller in `/proc/interrupts`
    pub irq_names: &'a [String],
}

/// The `eventN` of the first input device with the direct-touch property (`PROP` bit 1).
pub(crate) fn direct_event(devices: &str) -> Option<String> {
    devices.split("\n\n").find_map(|block| {
        let prop = block.lines().find_map(|l| l.strip_prefix("B: PROP="))?;
        let low = prop.split_whitespace().last()?;
        if u64::from_str_radix(low, 16).ok()? & 2 == 0 {
            return None;
        }
        let handlers = block.lines().find_map(|l| l.strip_prefix("H: Handlers="))?;
        handlers
            .split_whitespace()
            .find(|h| h.starts_with("event"))
            .map(String::from)
    })
}

/// Interrupts counted on all CPUs for the touch controller's line in `/proc/interrupts`.
fn touch_irqs(interrupts: &str, names: &[String]) -> Option<u64> {
    let line = interrupts
        .lines()
        .find(|l| names.iter().any(|n| l.contains(n.as_str())))?;
    let (_, counts) = line.split_once(':')?;
    Some(
        counts
            .split_whitespace()
            .map_while(|c| c.parse::<u64>().ok())
            .sum(),
    )
}

#[derive(Debug, PartialEq)]
struct Ev {
    kind: u16,
    code: u16,
    value: i32,
}

/// `od -An -v -t u2 -w16` of 32-bit input events: seconds, microseconds, type, code, value.
fn parse_od(dump: &str) -> Vec<Ev> {
    dump.lines()
        .filter_map(|l| {
            let f: Vec<u32> = l.split_whitespace().map_while(|w| w.parse().ok()).collect();
            (f.len() == 8).then(|| Ev {
                kind: f[4] as u16,
                code: f[5] as u16,
                value: (f[6] | (f[7] << 16)) as i32,
            })
        })
        .collect()
}

#[derive(Default, Debug, PartialEq)]
struct Summary {
    /// Distinct tracking ids: one per finger put down
    fingers: usize,
    /// Positions, one per report
    points: Vec<(i32, i32)>,
}

fn summarize(events: &[Ev]) -> Summary {
    let mut ids = BTreeSet::new();
    let (mut x, mut y, mut moved) = (0, 0, false);
    let mut points = Vec::new();
    for e in events {
        match (e.kind, e.code) {
            (EV_ABS, ABS_MT_TRACKING_ID) if e.value >= 0 => {
                ids.insert(e.value);
            }
            (EV_ABS, ABS_MT_POSITION_X) => (x, moved) = (e.value, true),
            (EV_ABS, ABS_MT_POSITION_Y) => (y, moved) = (e.value, true),
            (EV_SYN, SYN_REPORT) if moved => {
                points.push((x, y));
                moved = false;
            }
            _ => {}
        }
    }
    Summary {
        fingers: ids.len(),
        points,
    }
}

fn range(values: impl Iterator<Item = i32> + Clone) -> String {
    match (values.clone().min(), values.max()) {
        (Some(lo), Some(hi)) => format!("{lo}..{hi}"),
        _ => "-".into(),
    }
}

/// A shell function, `cue <text>`: the text alone on the tablet's own screen (the framebuffer
/// console, `/dev/tty0`).
pub(crate) const CUE: &str =
    r#"cue() { printf '\033[2J\033[H\n\n\n\n\n        %s\n' "$1" > /dev/tty0; }"#;

fn say(text: &str) {
    println!("{text}");
    let _ = std::io::stdout().flush();
}

/// Seconds of "get ready" on the tablet before the recording counts.
const LEAD: u64 = 5;

/// The shell script that records `secs` seconds of events while the tablet's own screen
/// (`/dev/tty0`, the framebuffer console) says when to touch. It prints `@@GO` when that starts.
fn capture_script(event: &str, secs: u64) -> String {
    format!(
        "{CUE}\n\
         rm -f {RAW}; cat /dev/input/{event} > {RAW} & P=$!\n\
         i={LEAD}; while [ $i -gt 0 ]; do cue \"GET READY ... $i\"; sleep 1; i=$((i-1)); done\n\
         printf '%s%s\\n' @@ GO\n\
         i={secs}; while [ $i -gt 0 ]; do cue \">>>  TOUCH NOW  <<<   $i s left: corners, then drag across\"; sleep 1; i=$((i-1)); done\n\
         kill $P; wait $P 2>/dev/null; cue \"STOP, thank you\"; true"
    )
}

pub fn run(o: &TouchTest) -> Result<()> {
    let short = Duration::from_secs(20);
    let mut shell = Shell::connect(o.port.as_deref(), Duration::ZERO)?;
    let (devices, _) = shell.run("cat /proc/bus/input/devices", short)?;
    let event = direct_event(&devices)
        .context("no touchscreen: no input device has the direct-touch property")?;
    let (irq_table, _) = shell.run("cat /proc/interrupts", short)?;
    let irqs_before = touch_irqs(&irq_table, o.irq_names)
        .with_context(|| format!("no {} line in /proc/interrupts", o.irq_names.join("/")))?;

    if std::io::stdin().is_terminal() {
        say("Press Enter when you are ready to touch the screen.");
        std::io::stdin().read_line(&mut String::new())?;
    }
    say("watch the tablet: it counts down and says TOUCH NOW");
    let secs = o.seconds;
    let script = capture_script(&event, secs);
    let mut started = None;
    let mut told = 0;
    let limit = Duration::from_secs(LEAD + secs + 20);
    shell.run_watching(&script, limit, |so_far| {
        let now = std::time::Instant::now();
        let t0 = match started {
            Some(t0) => t0,
            None if so_far.contains("@@GO") => {
                say(&format!(
                    "\n>>>>>>>>>>  TOUCH NOW  ({secs} seconds)  <<<<<<<<<<\n\
                     tap the four corners, then drag across the middle\n"
                ));
                *started.insert(now)
            }
            None => return,
        };
        let left = secs.saturating_sub(now.duration_since(t0).as_secs());
        if left > 0 && left.is_multiple_of(5) && told != left {
            told = left;
            say(&format!("  {left} s left"));
        }
    })?;
    say(">>>>>>>>>>  STOP  <<<<<<<<<<\n\nreading the events back...");

    let (dump, _) = shell.run(
        &format!("od -An -v -t u2 -w16 {RAW}"),
        Duration::from_secs(120),
    )?;
    std::fs::write(&o.out, &dump).with_context(|| format!("writing {}", o.out.display()))?;
    let (irq_table, _) = shell.run("cat /proc/interrupts", short)?;
    let irqs = touch_irqs(&irq_table, o.irq_names)
        .unwrap_or(irqs_before)
        .saturating_sub(irqs_before);

    let events = parse_od(&dump);
    let s = summarize(&events);
    say(&format!(
        "interrupts: {irqs}\nevents: {}  fingers: {}  positions: {}\nx: {}  y: {}\nraw dump: {}",
        events.len(),
        s.fingers,
        s.points.len(),
        range(s.points.iter().map(|p| p.0)),
        range(s.points.iter().map(|p| p.1)),
        o.out.display()
    ));
    for (i, p) in s.points.iter().enumerate() {
        if i < 5 || i + 5 >= s.points.len() {
            say(&format!("  #{i}: {p:?}"));
        }
    }
    ensure!(
        !s.points.is_empty(),
        "no touch reached the driver ({} interrupts)",
        irqs
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_script_shows_the_cue_without_echoing_the_marker() {
        let s = capture_script("event0", 3);
        assert!(s.contains("cat /dev/input/event0"));
        assert!(s.contains("> /dev/tty0"));
        // the typed script must not hold the marker the host waits for
        assert!(!s.contains("@@GO"));
    }

    #[test]
    fn picks_the_direct_touch_device() {
        let devices = "I: Bus=0019\nN: Name=\"keys\"\nH: Handlers=kbd event0 \nB: PROP=0\n\n\
                       I: Bus=0018\nN: Name=\"silead_ts\"\nH: Handlers=event1 \nB: PROP=2\n";
        assert_eq!(direct_event(devices).as_deref(), Some("event1"));
        assert_eq!(direct_event("H: Handlers=event0\nB: PROP=0\n"), None);
    }

    #[test]
    fn sums_interrupts_over_the_cpus() {
        let text = "           CPU0       CPU1\n 75:  1  2  x 38 Edge 4020000.mmc cd\n\
                    141:          3          4  sunxi_pio_edge  104 Edge      gsl1680\n";
        let names = ["gsl".to_string(), "silead".to_string()];
        assert_eq!(touch_irqs(text, &names), Some(7));
        assert_eq!(touch_irqs("CPU0\n", &names), None);
    }

    #[test]
    fn decodes_one_touch_and_its_release() {
        // type code value(lo hi), with the four time columns in front
        let dump = "0 0 0 0 3 57 0 0\n0 0 0 0 3 53 100 0\n0 0 0 0 3 54 200 0\n0 0 0 0 0 0 0 0\n\
                    0 0 0 0 3 53 110 0\n0 0 0 0 0 0 0 0\n0 0 0 0 3 57 65535 65535\n0 0 0 0 0 0 0 0\n";
        let events = parse_od(dump);
        assert_eq!(events.len(), 8);
        assert_eq!(events[6].value, -1);
        assert_eq!(
            summarize(&events),
            Summary {
                fingers: 1,
                points: vec![(100, 200), (110, 200)]
            }
        );
    }
}

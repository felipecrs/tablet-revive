//! A step that needs the person's hands: the instruction goes on the tablet's own screen (the test
//! kernel's console), and the wait ends on the event itself, not on a "done" in chat.

use std::time::Duration;

use anyhow::{Result, ensure};
use clap::ValueEnum;

use crate::shell::Shell;
use crate::touch::{CUE, direct_event};

#[derive(Clone, Copy, ValueEnum)]
pub enum Until {
    /// A finger on the screen
    Touch,
    /// A hardware button, such as power
    Key,
}

/// The `eventN`s that end the wait: the touchscreen, or every other input device.
fn events(devices: &str, until: Until) -> Vec<String> {
    let touch = direct_event(devices);
    match until {
        Until::Touch => touch.into_iter().collect(),
        Until::Key => devices
            .lines()
            .filter_map(|l| l.strip_prefix("H: Handlers="))
            .flat_map(str::split_whitespace)
            .filter(|w| w.starts_with("event") && touch.as_deref() != Some(*w))
            .map(String::from)
            .collect(),
    }
}

/// Shows `message` until one of `events` sends something or `secs` pass (exit status 1).
fn script(message: &str, events: &[String], secs: u64) -> String {
    let message = message.replace('\'', r"'\''");
    let readers: String = events
        .iter()
        .map(|e| format!("cat /dev/input/{e} >>/dev/ask.ev & P=\"$P $!\"\n"))
        .collect();
    format!(
        "{CUE}\n: >/dev/ask.ev; P=\n{readers}\
         i={secs}; while [ $i -gt 0 ] && ! [ -s /dev/ask.ev ]; do cue '{message}'\" ($i s)\"; sleep 1; i=$((i-1)); done\n\
         kill $P\n\
         if [ -s /dev/ask.ev ]; then cue 'OK, thank you'; else cue 'No answer, stopping'; false; fi"
    )
}

/// Whether the person did it in time.
pub fn ask(message: &str, until: Until, secs: u64) -> Result<bool> {
    let mut shell = Shell::connect(None, Duration::ZERO)?;
    let (devices, _) = shell.run("cat /proc/bus/input/devices", Duration::from_secs(20))?;
    let events = events(&devices, until);
    ensure!(!events.is_empty(), "no input device of that kind");
    println!("on the tablet's screen: {message}");
    let (_, status) = shell.run(
        &script(message, &events, secs),
        Duration::from_secs(secs + 20),
    )?;
    Ok(status == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICES: &str = "N: Name=\"axp20x-pek\"\nH: Handlers=kbd event0 \nB: PROP=0\nB: EV=3\n\n\
                           N: Name=\"silead_ts\"\nH: Handlers=event1 \nB: PROP=2\nB: EV=b\n\n\
                           N: Name=\"lid event\"\nH: Handlers=event2 \nB: PROP=0\n";

    #[test]
    fn a_touch_and_a_button_wait_on_different_devices() {
        assert_eq!(events(DEVICES, Until::Touch), ["event1"]);
        assert_eq!(events(DEVICES, Until::Key), ["event0", "event2"]);
    }

    #[test]
    fn a_quote_in_the_message_stays_text() {
        let s = script("tap 'OK'; reboot", &["event0".into()], 5);
        assert!(s.contains(r"cue 'tap '\''OK'\''; reboot'"));
        assert!(s.contains("cat /dev/input/event0 "));
    }
}

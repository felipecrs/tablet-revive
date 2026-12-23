//! One tablet, several agents: a lock file in the temp folder says who is using it, and a queue
//! file says who is next. Commands that change what the tablet runs refuse while another owner
//! (`TABLET_OWNER`) holds it, and a lock that was forgotten runs out by itself.
//!
//! The lock file stays "owner, expiry" so that older builds still honour it; they ignore the queue.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};

use crate::timing::human;

fn path() -> PathBuf {
    std::env::temp_dir().join("tablet-revive.lock")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Who holds the lock and for how many more seconds, from the file's text.
fn holder(text: &str, now: u64) -> Option<(&str, u64)> {
    let (owner, expires) = text.trim().split_once('\n')?;
    let left = expires.parse::<u64>().ok()?.checked_sub(now)?;
    (left > 0).then_some((owner, left))
}

/// The lock file, held with an OS lock while it is read and written, so that two agents cannot both
/// take the tablet, and its text.
fn open() -> Result<(File, String)> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path())
        .context("opening the lock file")?;
    file.lock().context("locking the lock file")?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok((file, text))
}

fn replace(file: &mut File, text: &str) -> Result<()> {
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(text.as_bytes())
        .context("writing the lock file")
}

fn refuse(owner: &str, left: u64) -> anyhow::Error {
    anyhow::anyhow!(
        "the tablet is held by {owner} for {} more: wait, or ask them to `tablet-revive unlock {owner}`",
        human(Duration::from_secs(left))
    )
}

/// Fails if someone else holds the tablet.
pub fn check() -> Result<()> {
    let me = std::env::var("TABLET_OWNER").unwrap_or_default();
    let (_file, text) = open()?;
    match holder(&text, now()) {
        Some((owner, left)) if owner != me => Err(refuse(owner, left)),
        _ => Ok(()),
    }
}

/// A waiter polls every `POLL`; one that has not for `GONE` seconds has given up.
const POLL: Duration = Duration::from_secs(2);
const GONE: u64 = 20;

/// The queue, first in line first, from lines of "name last-seen".
fn waiting(text: &str, now: u64) -> Vec<(String, u64)> {
    text.lines()
        .filter_map(|l| {
            let (name, seen) = l.rsplit_once(' ')?;
            let seen: u64 = seen.parse().ok()?;
            (now.saturating_sub(seen) <= GONE).then(|| (name.to_string(), seen))
        })
        .collect()
}

/// Puts `owner` in the queue, or says it is still there. `first` moves it to the head.
fn stand_in_line(queue: &mut Vec<(String, u64)>, owner: &str, now: u64, first: bool) {
    match queue.iter().position(|(n, _)| n == owner) {
        Some(at) => queue[at].1 = now,
        None => queue.push((owner.into(), now)),
    }
    if first && let Some(at) = queue.iter().position(|(n, _)| n == owner) {
        let me = queue.remove(at);
        queue.insert(0, me);
    }
}

/// Whether `owner` gets the tablet now: it already has it, or it is free and nobody is ahead.
fn may_take(holder: Option<(&str, u64)>, queue: &[(String, u64)], owner: &str) -> bool {
    match holder {
        Some((other, _)) => other == owner,
        None => queue.first().is_none_or(|(n, _)| n == owner),
    }
}

fn names(queue: &[(String, u64)]) -> String {
    let names: Vec<&str> = queue.iter().map(|(n, _)| n.as_str()).collect();
    names.join(", ")
}

/// The queue file, only touched while the lock file is held.
fn queue_path() -> PathBuf {
    path().with_extension("queue")
}

fn read_queue() -> Vec<(String, u64)> {
    waiting(
        &std::fs::read_to_string(queue_path()).unwrap_or_default(),
        now(),
    )
}

fn write_queue(queue: &[(String, u64)]) -> Result<()> {
    let text: String = queue.iter().map(|(n, t)| format!("{n} {t}\n")).collect();
    std::fs::write(queue_path(), text).context("writing the queue file")
}

/// Takes or renews the lock for `owner`; without an owner, says who has it and who waits. With
/// `wait` (minutes) it stands in line until the tablet is free, at the head of it with `first`.
pub fn lock(owner: Option<&str>, minutes: u64, wait: Option<u64>, first: bool) -> Result<()> {
    let Some(owner) = owner else {
        let (_file, text) = open()?;
        let queue = read_queue();
        match holder(&text, now()) {
            Some((o, left)) => print!("held by {o}, {} left", human(Duration::from_secs(left))),
            None => print!("free"),
        }
        match queue.is_empty() {
            true => println!(),
            false => println!("; waiting: {}", names(&queue)),
        }
        return Ok(());
    };
    ensure!(
        !owner.is_empty() && !owner.contains(char::is_whitespace),
        "a plain name"
    );
    let deadline = now() + wait.unwrap_or(0) * 60;
    let mut said = false;
    loop {
        let (mut file, text) = open()?;
        let current = holder(&text, now());
        let mut queue = read_queue();
        if wait.is_some() && current.is_none_or(|(o, _)| o != owner) {
            stand_in_line(&mut queue, owner, now(), first && !said);
        }
        if may_take(current, &queue, owner) {
            queue.retain(|(n, _)| n != owner);
            write_queue(&queue)?;
            replace(&mut file, &format!("{owner}\n{}\n", now() + minutes * 60))?;
            eprintln!("locked for {owner}, {minutes} minutes");
            if !queue.is_empty() {
                eprintln!(
                    "waiting for it: {}: unlock as soon as you can",
                    names(&queue)
                );
            }
            return Ok(());
        }
        if wait.is_none() {
            return Err(match current {
                Some((other, left)) => refuse(other, left),
                None => anyhow::anyhow!(
                    "free, but {} is waiting: stand in line with `--wait`",
                    names(&queue)
                ),
            });
        }
        if now() >= deadline {
            queue.retain(|(n, _)| n != owner);
            write_queue(&queue)?;
            bail!("the tablet did not come free in time");
        }
        write_queue(&queue)?;
        if !said {
            let held = current.map_or("free".to_string(), |(o, left)| {
                format!("held by {o} for up to {}", human(Duration::from_secs(left)))
            });
            eprintln!("waiting: {held}; in line: {}", names(&queue));
            said = true;
        }
        drop(file);
        sleep(POLL);
    }
}

/// Moves the expiry of a lock `owner` holds, without a word.
fn renew(owner: &str, minutes: u64) -> Result<()> {
    let (mut file, text) = open()?;
    if let Some((other, left)) = holder(&text, now())
        && other != owner
    {
        return Err(refuse(other, left));
    }
    replace(&mut file, &format!("{owner}\n{}\n", now() + minutes * 60))
}

/// Holds the tablet for `owner` while `command` runs, however long that takes, and returns its exit
/// status. Unlocks when it ends, unless it runs inside another such command of the same owner.
pub fn hold(
    owner: &str,
    minutes: u64,
    wait: Option<u64>,
    first: bool,
    command: &[String],
) -> Result<i32> {
    let nested = std::env::var("TABLET_HELD").is_ok_and(|held| held == owner);
    lock(Some(owner), minutes, wait, first)?;
    // caught only now, so that Ctrl-C still ends a wait in line. From here it reaches the command
    // too: that ends, and this process lives on to unlock
    let status = ctrlc::set_handler(|| {})
        .context("catching Ctrl-C")
        .and_then(|()| while_holding(owner, minutes, command));
    if !nested && let Err(e) = unlock(owner) {
        eprintln!("could not unlock: {e}");
    }
    status
}

/// The file a shell would run for `name`. Windows itself looks in System32 before `PATH`, where
/// `bash` is WSL's, which never sees `TABLET_OWNER`.
fn on_path(name: &str) -> PathBuf {
    if name.contains(['/', '\\']) {
        return name.into();
    }
    let file = match Path::new(name).extension() {
        Some(_) => name.to_string(),
        None => format!("{name}{}", std::env::consts::EXE_SUFFIX),
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(&file))
        .find(|found| found.is_file())
        .unwrap_or_else(|| name.into())
}

fn while_holding(owner: &str, minutes: u64, command: &[String]) -> Result<i32> {
    let mut child = Command::new(on_path(&command[0]))
        .args(&command[1..])
        .env("TABLET_OWNER", owner)
        .env("TABLET_HELD", owner)
        .spawn()
        .with_context(|| format!("running {}", command[0]))?;
    let mut renewed = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(1));
        }
        if renewed.elapsed() >= Duration::from_secs(minutes * 30) {
            if let Err(e) = renew(owner, minutes) {
                eprintln!("could not renew the lock: {e}");
            }
            renewed = Instant::now();
        }
        sleep(Duration::from_millis(200));
    }
}

pub fn unlock(owner: &str) -> Result<()> {
    let (mut file, text) = open()?;
    if let Some((other, _)) = holder(&text, now())
        && other != owner
    {
        bail!("{other} holds it, not {owner}");
    }
    replace(&mut file, "")?;
    match read_queue().first() {
        Some((next, _)) => eprintln!("free; next: {next}"),
        None => eprintln!("free"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_names_its_owner_until_it_runs_out() {
        assert_eq!(holder("display\n100\n", 40), Some(("display", 60)));
        assert_eq!(holder("display\n100\n", 100), None);
        assert_eq!(holder("display\n100\n", 200), None);
        assert_eq!(holder("", 0), None);
    }

    #[test]
    fn the_queue_is_served_in_order_unless_someone_goes_first() {
        let mut queue = waiting("wifi 100\nsound 60\n", 100);
        assert_eq!(names(&queue), "wifi", "sound stopped polling");
        stand_in_line(&mut queue, "power", 101, false);
        stand_in_line(&mut queue, "wifi", 102, false);
        assert_eq!(names(&queue), "wifi, power");
        assert!(may_take(None, &queue, "wifi"));
        assert!(!may_take(None, &queue, "power"));
        assert!(!may_take(Some(("cheip", 60)), &queue, "wifi"));
        assert!(may_take(Some(("power", 60)), &queue, "power"), "renewing");
        stand_in_line(&mut queue, "main", 103, true);
        assert_eq!(names(&queue), "main, wifi, power");
    }
}

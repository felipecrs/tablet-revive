//! One tablet, several agents: a lock file in the temp folder says who is using it. Commands that
//! change what the tablet runs refuse while another owner (`TABLET_OWNER`) holds it, and a lock
//! that was forgotten runs out by itself.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

/// Takes or renews the lock for `owner`; without an owner, says who has it.
pub fn lock(owner: Option<&str>, minutes: u64) -> Result<()> {
    let (mut file, text) = open()?;
    let current = holder(&text, now());
    let Some(owner) = owner else {
        match current {
            Some((o, left)) => println!("held by {o}, {} left", human(Duration::from_secs(left))),
            None => println!("free"),
        }
        return Ok(());
    };
    ensure!(!owner.contains('\n') && !owner.is_empty(), "a plain name");
    if let Some((other, left)) = current
        && other != owner
    {
        return Err(refuse(other, left));
    }
    replace(&mut file, &format!("{owner}\n{}\n", now() + minutes * 60))?;
    println!("locked for {owner}, {minutes} minutes");
    Ok(())
}

pub fn unlock(owner: &str) -> Result<()> {
    let (mut file, text) = open()?;
    if let Some((other, _)) = holder(&text, now())
        && other != owner
    {
        bail!("{other} holds it, not {owner}");
    }
    replace(&mut file, "")?;
    println!("free");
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
}

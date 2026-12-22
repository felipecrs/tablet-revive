//! One tablet, several agents: a lock file in the temp folder says who is using it. Commands that
//! change what the tablet runs refuse while another owner (`TABLET_OWNER`) holds it, and a lock
//! that was forgotten runs out by itself.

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

fn read() -> String {
    std::fs::read_to_string(path()).unwrap_or_default()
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
    match holder(&read(), now()) {
        Some((owner, left)) if owner != me => Err(refuse(owner, left)),
        _ => Ok(()),
    }
}

/// Takes or renews the lock for `owner`; without an owner, says who has it.
pub fn lock(owner: Option<&str>, minutes: u64) -> Result<()> {
    let text = read();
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
    std::fs::write(path(), format!("{owner}\n{}\n", now() + minutes * 60))
        .context("writing the lock file")?;
    println!("locked for {owner}, {minutes} minutes");
    Ok(())
}

pub fn unlock(owner: &str) -> Result<()> {
    match holder(&read(), now()) {
        Some((other, _)) if other != owner => bail!("{other} holds it, not {owner}"),
        Some(_) => std::fs::remove_file(path()).context("removing the lock file")?,
        None => {}
    }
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

//! `load-url`: make Fully Kiosk Browser load a page over adb with an Android VIEW intent. No
//! Remote Admin password is involved. For maintenance on a tablet whose kiosk dashboard has no
//! sidebar: open one of its pages, then load the start URL again.

use anyhow::{Context, Result, bail, ensure};

use crate::device::adb;

const ACTIVITY: &str = "de.ozerov.fully.FullyActivity";

pub struct LoadUrl<'a> {
    pub serial: Option<&'a str>,
    pub package: &'a str,
    /// A full URL, a path starting with `/` (added to the start URL's host), or none for the start URL.
    pub target: Option<&'a str>,
}

/// `scheme://host[:port]` of a URL, without the path.
fn origin(url: &str) -> Option<&str> {
    let after = url.find("://")? + 3;
    Some(&url[..url[after..].find('/').map_or(url.len(), |i| after + i)])
}

/// The first line of the `startURL` preference as `grep -o` printed it (`startURL">https://...`).
fn parse_start_url(grep_output: &str) -> Option<String> {
    let line = grep_output
        .lines()
        .find_map(|l| l.split_once('>').map(|(_, v)| v))?;
    let url = line.trim().replace("&amp;", "&");
    (!url.is_empty()).then_some(url)
}

fn resolve(target: Option<&str>, start: &str) -> Result<String> {
    let url = match target {
        None => start.to_string(),
        Some(t) if t.starts_with('/') => {
            format!("{}{t}", origin(start).context("the start URL has no host")?)
        }
        Some(t) if t.contains("://") => t.to_string(),
        Some(t) => bail!("give a full URL or a path starting with /, not {t:?}"),
    };
    ensure!(!url.contains('\''), "the URL must not contain a quote");
    Ok(url)
}

fn start_url(serial: Option<&str>, package: &str) -> Result<String> {
    let prefs = format!("/data/data/{package}/shared_prefs/{package}_preferences.xml");
    let out = adb(
        serial,
        &[
            "shell",
            &format!("su 0 sh -c 'grep -o -E \"startURL.>[^<]*\" {prefs}'"),
        ],
    )
    .context("reading Fully's start URL needs root (`su 0`); pass a full URL instead")?;
    parse_start_url(&out).context("Fully has no start URL set")
}

pub fn load_url(l: &LoadUrl) -> Result<()> {
    let s = l.serial;
    ensure!(
        adb(s, &["get-state"])?.trim() == "device",
        "tablet is not in Android with adb on"
    );
    let url = match l.target {
        Some(t) if t.contains("://") => resolve(Some(t), "")?,
        _ => resolve(l.target, &start_url(s, l.package)?)?,
    };
    adb(s, &["shell", "input keyevent KEYCODE_WAKEUP"])?;
    let started = adb(
        s,
        &[
            "shell",
            &format!(
                "am start -n {}/{ACTIVITY} -a android.intent.action.VIEW -d '{url}'",
                l.package
            ),
        ],
    )?;
    ensure!(
        !started.contains("Error"),
        "am start failed: {}",
        started.trim()
    );
    // The URL can name the owner's host, so print the request, not the address.
    println!(
        "asked Fully to load {}; it takes a few seconds",
        l.target.unwrap_or("its start URL")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_drops_the_path() {
        assert_eq!(
            origin("https://kiosk.example:8080/dash/view?x=1"),
            Some("https://kiosk.example:8080")
        );
        assert_eq!(origin("http://10.0.0.2"), Some("http://10.0.0.2"));
        assert_eq!(origin("nonsense"), None);
    }

    #[test]
    fn reads_the_first_start_url_and_unescapes_it() {
        assert_eq!(
            parse_start_url("startURL\">https://h/a?b=1&amp;c=2\n").as_deref(),
            Some("https://h/a?b=1&c=2")
        );
        assert_eq!(parse_start_url("startURL\">\n"), None);
        assert_eq!(parse_start_url(""), None);
    }

    #[test]
    fn resolves_paths_full_urls_and_the_start_url() {
        let start = "https://h.example/tab/view";
        assert_eq!(resolve(None, start).unwrap(), start);
        assert_eq!(
            resolve(Some("/settings"), start).unwrap(),
            "https://h.example/settings"
        );
        assert_eq!(
            resolve(Some("https://other/x"), start).unwrap(),
            "https://other/x"
        );
        assert!(resolve(Some("profile"), start).is_err());
        assert!(resolve(Some("/a'b"), start).is_err());
    }
}

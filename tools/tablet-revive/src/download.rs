//! Download a ROM or tool: resume a partial file, check its SHA-256, and get the file rather than a
//! web page from SourceForge, which serves HTML to anything that looks like a browser.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};

const AGENT: &str = concat!("tablet-revive/", env!("CARGO_PKG_VERSION"));
/// SourceForge sends the file only to a download tool.
const SOURCEFORGE_AGENT: &str = "Wget";

/// The URL to fetch and the user agent to send. Every SourceForge link goes through
/// `downloads.sourceforge.net`.
fn resolve(url: &str) -> (String, &'static str) {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return (url.into(), AGENT);
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.strip_prefix("www.").unwrap_or(host);
    if !(host == "sourceforge.net" || host.ends_with(".sourceforge.net")) {
        return (url.into(), AGENT);
    }
    // the project page's link: /projects/<project>/files/<path>[/download][?...]
    let path = match path
        .strip_prefix("projects/")
        .and_then(|p| p.split_once("/files/"))
    {
        Some((project, file)) => {
            let file = file.split('?').next().unwrap_or(file);
            let file = file.trim_end_matches('/');
            let file = file.strip_suffix("/download").unwrap_or(file);
            format!("project/{project}/{file}")
        }
        None => path.into(),
    };
    (
        format!("https://downloads.sourceforge.net/{path}"),
        SOURCEFORGE_AGENT,
    )
}

/// The file's name from a URL: its last path segment, `%XX` decoded.
fn file_name(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let name = path.trim_end_matches('/').rsplit('/').next()?.as_bytes();
    let mut out = Vec::with_capacity(name.len());
    let mut i = 0;
    while i < name.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match name[i..] {
            [b'%', a, b, ..] if hex(a).is_some() && hex(b).is_some() => {
                out.push((hex(a)? * 16 + hex(b)?) as u8);
                i += 3;
            }
            _ => {
                out.push(name[i]);
                i += 1;
            }
        }
    }
    let name = String::from_utf8(out).ok()?;
    // a decoded separator or ".." must not steer the file somewhere else
    (!name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != "..").then_some(name)
}

fn sha256_of(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut hash = Sha256::new();
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect());
        }
        hash.update(&chunk[..n]);
    }
}

pub fn run(url: &str, out: Option<&Path>, sha256: Option<&str>) -> Result<()> {
    let (url, agent) = resolve(url);
    let out = match out {
        Some(p) => p.to_path_buf(),
        None => {
            PathBuf::from(file_name(&url).context("no file name in the URL: give --out <file>")?)
        }
    };
    let want = sha256.map(str::to_ascii_lowercase);
    if out.exists() {
        let have = sha256_of(&out)?;
        ensure!(
            want.as_deref() == Some(have.as_str()),
            "{} exists already (sha256 {have}); move it away or give --out",
            out.display()
        );
        println!("{} is already there, checksum right", out.display());
        return Ok(());
    }

    // named after the URL too: the bytes left by another one must not be continued
    let tag = Sha256::digest(url.as_bytes());
    let part = PathBuf::from(format!(
        "{}.{:02x}{:02x}.part",
        out.display(),
        tag[0],
        tag[1]
    ));
    let have = std::fs::metadata(&part).map_or(0, |m| m.len());
    println!("{url}");
    let mut request = ureq::get(&url).header("User-Agent", agent);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut response = match request.call() {
        // nothing past the end of the .part file (complete, or of another version): start over
        Err(ureq::Error::StatusCode(416)) if have > 0 => {
            std::fs::remove_file(&part)?;
            return run(&url, Some(&out), sha256);
        }
        other => other.with_context(|| format!("fetching {url}"))?,
    };
    let page = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    ensure!(
        !page || out.extension().is_some_and(|e| e == "html" || e == "htm"),
        "the server sent a web page instead of the file: check the link"
    );
    let resumed = response.status() == 206;
    let mut file = OpenOptions::new()
        .create(true)
        .append(resumed)
        .write(true)
        .truncate(!resumed)
        .open(&part)
        .with_context(|| format!("writing {}", part.display()))?;
    let mut total = if resumed { have } else { 0 };
    let mut body = response.body_mut().as_reader();
    let mut chunk = vec![0u8; 1 << 16];
    let mut told = Instant::now();
    loop {
        let n = body
            .read(&mut chunk)
            .context("the download broke off; run it again to resume")?;
        if n == 0 {
            break;
        }
        file.write_all(&chunk[..n])?;
        total += n as u64;
        if told.elapsed() >= Duration::from_secs(5) {
            told = Instant::now();
            println!("  {} MB", total / 1_000_000);
        }
    }
    drop(file);

    let got = sha256_of(&part)?;
    if let Some(want) = want
        && want != got
    {
        bail!(
            "checksum mismatch: wanted {want}, got {got}; kept as {}",
            part.display()
        );
    }
    std::fs::rename(&part, &out)?;
    println!("{} bytes: {}\nsha256 {got}", total, out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sourceforge_links_go_to_the_download_host_as_wget() {
        let want = (
            "https://downloads.sourceforge.net/project/p/dir/rom%201.zip".to_string(),
            "Wget",
        );
        for url in [
            "https://sourceforge.net/projects/p/files/dir/rom%201.zip/download",
            "https://sourceforge.net/projects/p/files/dir/rom%201.zip/download?ts=1",
            "http://www.sourceforge.net/projects/p/files/dir/rom%201.zip",
            "https://master.dl.sourceforge.net/project/p/dir/rom%201.zip",
            "https://downloads.sourceforge.net/project/p/dir/rom%201.zip",
        ] {
            assert_eq!(resolve(url), want, "{url}");
        }
    }

    #[test]
    fn other_hosts_are_left_alone() {
        for url in [
            "https://example.com/a.img",
            "https://notsourceforge.net/a.img",
        ] {
            assert_eq!(resolve(url), (url.to_string(), AGENT));
        }
    }

    #[test]
    fn file_names_are_decoded_and_cannot_leave_the_folder() {
        assert_eq!(
            file_name("https://x/y/rom%201.zip?a=b").as_deref(),
            Some("rom 1.zip")
        );
        assert_eq!(file_name("https://x/..%2f..%2fetc"), None);
        assert_eq!(file_name("https://x/%2E%2E"), None);
    }
}

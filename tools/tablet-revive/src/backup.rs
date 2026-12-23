//! `backup` and `restore`: carry an app's data (settings, logins) across a reflash so nothing has
//! to be configured again. Needs adb and a rooted build (`su 0`, as on userdebug GSIs).
//! The backup holds credentials (logins, Wi-Fi): keep it out of the repository.

use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::device::adb;

/// Directories of the app that are rebuilt by the install and must not be restored.
const SKIP: &[&str] = &["cache", "code_cache", "lib"];
const WIFI_STORE: &str = "/data/misc/wifi/WifiConfigStore.xml";
const REMOTE_TAR: &str = "/data/local/tmp/tablet-revive-data.tar";
const REMOTE_WIFI: &str = "/data/local/tmp/tablet-revive-wifi.xml";

pub struct Backup<'a> {
    pub serial: Option<&'a str>,
    pub package: &'a str,
    pub out: &'a Path,
    pub wifi: bool,
}

pub struct Restore<'a> {
    pub serial: Option<&'a str>,
    pub from: &'a Path,
    pub wifi: bool,
    pub dry_run: bool,
    pub yes: bool,
}

fn root(serial: Option<&str>, cmd: &str) -> Result<String> {
    adb(serial, &["shell", &format!("su 0 sh -c '{cmd}'")])
}

fn need_root(serial: Option<&str>) -> Result<()> {
    let id = root(serial, "id -u").unwrap_or_default();
    ensure!(
        id.trim() == "0",
        "`su 0` does not give root here; backup and restore need a userdebug or rooted build"
    );
    Ok(())
}

/// `Device Owner:` block of `dumpsys device_policy`: the admin receiver, if the package owns the device.
fn device_owner_component(dump: &str, package: &str) -> Option<String> {
    let mut lines = dump.lines().skip_while(|l| l.trim() != "Device Owner:");
    lines.next()?;
    let admin = lines.next()?.trim().strip_prefix("admin=ComponentInfo{")?;
    let comp = admin.strip_suffix('}')?;
    comp.starts_with(&format!("{package}/"))
        .then(|| comp.to_string())
}

/// True for a complete tar: ustar header first, two empty blocks last, whole 512-byte blocks.
fn complete_tar(bytes: &[u8]) -> bool {
    bytes.len() >= 1536
        && bytes.len().is_multiple_of(512)
        && bytes.get(257..262) == Some(b"ustar")
        && bytes[bytes.len() - 1024..].iter().all(|&b| b == 0)
}

/// An Android package name: dot-separated words that start with a letter. It ends up in a root
/// `rm`, where a name such as `.` or `..` would take every app's data with it.
fn package_name(name: &str) -> Result<&str> {
    let word = |w: &str| {
        w.starts_with(|c: char| c.is_ascii_alphabetic())
            && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    ensure!(
        name.contains('.') && name.split('.').all(word),
        "not a package name: {name:?}"
    );
    Ok(name)
}

/// Root shell commands that replace the data of `base/pkg` with the archive's, give the files to
/// the app's (new) uid, relabel them for SELinux and delete the archive. The old files go first:
/// a journal left over next to a restored database corrupts it. `base` is `/data/data` for real.
fn extract_script(base: &str, pkg: &str, uid: &str, tar: &str) -> String {
    let skip_tar: String = SKIP
        .iter()
        .map(|d| format!(" --exclude {pkg}/{d}"))
        .collect();
    let keep: String = SKIP.iter().map(|d| format!(" ! -name {d}")).collect();
    format!(
        "cd {base} && tar -tf {tar} >/dev/null && find {pkg} -mindepth 1 -maxdepth 1{keep} -exec rm -rf {{}} + && tar -xf {tar}{skip_tar} && find {pkg} -mindepth 1 -maxdepth 1{keep} -exec chown -R {uid}:{uid} {{}} + && restorecon -R {pkg}; s=$?; rm -f {tar}; exit $s"
    )
}

fn read_manifest(dir: &Path) -> Result<Vec<(String, String)>> {
    let text = std::fs::read_to_string(dir.join("manifest.txt"))
        .with_context(|| format!("{} is not a backup folder", dir.display()))?;
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect())
}

fn get<'a>(m: &'a [(String, String)], key: &str) -> Option<&'a str> {
    m.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Runs a root command that writes `remote`, then pulls that file and deletes it. Not
/// `exec-out su ...`: on the M9S-Go that turned every \n into \r\n and corrupted the binary data.
fn pull_made(serial: Option<&str>, make: &str, remote: &str, dest: &Path) -> Result<()> {
    let made = root(serial, &format!("{make} && chmod 644 {remote}"))
        .and_then(|_| adb(serial, &["pull", remote, &dest.to_string_lossy()]).map(drop));
    root(serial, &format!("rm -f {remote}")).ok();
    made
}

pub fn backup(b: &Backup) -> Result<()> {
    let s = b.serial;
    ensure!(
        adb(s, &["get-state"])?.trim() == "device",
        "tablet is not in Android with adb on"
    );
    need_root(s)?;
    let pkg = package_name(b.package)?;
    let paths = adb(s, &["shell", &format!("pm path {pkg}")])?;
    let apks: Vec<&str> = paths
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:"))
        .collect();
    ensure!(!apks.is_empty(), "{pkg} is not installed");
    std::fs::create_dir_all(b.out.join("apks"))?;
    for (i, apk) in apks.iter().enumerate() {
        let dest = b.out.join("apks").join(format!(
            "{i}-{}",
            apk.rsplit('/').next().unwrap_or("base.apk")
        ));
        adb(s, &["pull", apk, &dest.to_string_lossy()])?;
    }
    let version = adb(
        s,
        &[
            "shell",
            &format!("dumpsys package {pkg} | grep versionName"),
        ],
    )?;
    let owner = device_owner_component(&adb(s, &["shell", "dumpsys device_policy"])?, pkg);
    let fingerprint = adb(s, &["shell", "getprop ro.build.fingerprint"])?;

    // Stop the app so its databases are not written to while they are copied.
    adb(s, &["shell", &format!("am force-stop {pkg}")])?;
    let skips: String = SKIP
        .iter()
        .map(|d| format!(" --exclude {pkg}/{d}"))
        .collect();
    let tar = b.out.join("data.tar");
    let copied = pull_made(
        s,
        &format!("tar -cf {REMOTE_TAR} -C /data/data{skips} {pkg}"),
        REMOTE_TAR,
        &tar,
    );
    // start the app again before a failed copy returns
    adb(
        s,
        &[
            "shell",
            &format!("monkey -p {pkg} -c android.intent.category.LAUNCHER 1"),
        ],
    )
    .ok();
    copied?;
    let bytes = std::fs::read(&tar)?;
    ensure!(
        complete_tar(&bytes),
        "data.tar is truncated or not a tar; the app's data was not backed up"
    );
    let wifi = if b.wifi {
        pull_made(
            s,
            &format!("cp {WIFI_STORE} {REMOTE_WIFI}"),
            REMOTE_WIFI,
            &b.out.join("WifiConfigStore.xml"),
        )?;
        true
    } else {
        false
    };
    std::fs::write(
        b.out.join("manifest.txt"),
        format!(
            "package={pkg}\nversion={}\ndevice_owner={}\nwifi={wifi}\nsource_build={}\n",
            version.trim().trim_start_matches("versionName="),
            owner.as_deref().unwrap_or(""),
            fingerprint.trim()
        ),
    )?;
    println!(
        "backed up {pkg} ({} apk files, {} MB of data{}) to {}. It holds logins: keep it private.",
        apks.len(),
        bytes.len() / 1_000_000,
        if wifi { ", Wi-Fi settings" } else { "" },
        b.out.display()
    );
    Ok(())
}

pub fn restore(r: &Restore) -> Result<()> {
    let s = r.serial;
    let m = read_manifest(r.from)?;
    let pkg = package_name(get(&m, "package").context("manifest.txt has no package")?)?;
    let owner = get(&m, "device_owner").filter(|o| !o.is_empty());
    let tar = r.from.join("data.tar");
    ensure!(
        complete_tar(&std::fs::read(&tar)?),
        "{} is truncated",
        tar.display()
    );
    // before anything changes on the tablet
    let store = r.from.join("WifiConfigStore.xml");
    ensure!(
        !r.wifi || store.exists(),
        "the backup has no Wi-Fi settings"
    );
    ensure!(
        adb(s, &["get-state"])?.trim() == "device",
        "tablet is not in Android with adb on"
    );
    need_root(s)?;
    println!(
        "plan: install {pkg}, {}, restore its data{}",
        owner.map_or("no device owner to set".to_string(), |o| format!(
            "make it device owner ({o})"
        )),
        if r.wifi {
            " and the Wi-Fi settings"
        } else {
            ""
        }
    );
    if r.dry_run {
        println!("dry run: nothing was changed");
        return Ok(());
    }
    ensure!(
        r.yes,
        "restore overwrites the app's data: pass --yes only after the user said yes in chat"
    );

    let installed =
        adb(s, &["shell", &format!("pm path {pkg}")]).is_ok_and(|o| o.contains("package:"));
    if !installed {
        let mut apks: Vec<_> = std::fs::read_dir(r.from.join("apks"))?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .collect();
        apks.sort();
        ensure!(!apks.is_empty(), "no apks in the backup");
        let files: Vec<String> = apks
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let mut args = vec![if files.len() > 1 {
            "install-multiple"
        } else {
            "install"
        }];
        args.extend(files.iter().map(String::as_str));
        adb(s, &args)?;
    }
    if let Some(comp) = owner {
        let current = adb(s, &["shell", "dumpsys device_policy"])?;
        if device_owner_component(&current, pkg).is_none() {
            adb(s, &["shell", &format!("dpm set-device-owner {comp}")]).context(
                "dpm refused: it needs a single user and no accounts on the tablet (remove accounts, or reset the setup)",
            )?;
        }
    }
    adb(s, &["shell", &format!("am force-stop {pkg}")])?;
    let uid = root(s, &format!("stat -c %u /data/data/{pkg}"))?;
    let uid = uid.trim();
    ensure!(
        uid.parse::<u32>().is_ok(),
        "could not read the app's uid: {uid}"
    );
    adb(s, &["push", &tar.to_string_lossy(), REMOTE_TAR])?;
    let out = root(s, &extract_script("/data/data", pkg, uid, REMOTE_TAR)).context(
        "extracting the data failed; the app's data may be half restored: run restore again",
    )?;
    if !out.trim().is_empty() {
        println!("{}", out.trim());
    }
    if r.wifi {
        adb(
            s,
            &[
                "push",
                &store.to_string_lossy(),
                "/data/local/tmp/WifiConfigStore.xml",
            ],
        )?;
        root(
            s,
            &format!(
                "cp /data/local/tmp/WifiConfigStore.xml {WIFI_STORE} && chown wifi:wifi {WIFI_STORE} && chmod 600 {WIFI_STORE} && restorecon {WIFI_STORE}; s=$?; rm -f /data/local/tmp/WifiConfigStore.xml; exit $s"
            ),
        )?;
        println!("Wi-Fi settings copied; they load after a reboot (`adb reboot`)");
    }
    adb(
        s,
        &[
            "shell",
            &format!("monkey -p {pkg} -c android.intent.category.LAUNCHER 1"),
        ],
    )
    .ok();
    println!("restored {pkg}; open it and check the login and settings");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tar_with(len_blocks: usize) -> Vec<u8> {
        let mut v = vec![0u8; len_blocks * 512];
        v[257..262].copy_from_slice(b"ustar");
        v
    }

    #[test]
    fn accepts_only_a_complete_tar() {
        assert!(complete_tar(&tar_with(4)));
        assert!(!complete_tar(&tar_with(2)[..1000]));
        let mut cut = tar_with(4);
        cut[3 * 512] = 1;
        assert!(
            !complete_tar(&cut),
            "data in the last blocks means no end marker"
        );
        assert!(!complete_tar(&vec![0u8; 4096]), "no ustar header");
    }

    #[test]
    fn extract_script_skips_rebuilt_dirs_and_hands_files_to_the_new_uid() {
        let s = extract_script("/data/data", "com.x", "10200", "/t.tar");
        // the old files are removed only after the archive reads, and before it unpacks
        let at = |part: &str| s.find(part).unwrap_or_else(|| panic!("no {part}: {s}"));
        assert!(s.starts_with("cd /data/data && tar -tf /t.tar"));
        assert!(at("tar -tf") < at("-exec rm -rf") && at("-exec rm -rf") < at("tar -xf"));
        // a failed step must not be hidden by the archive's removal
        assert!(s.ends_with("s=$?; rm -f /t.tar; exit $s"));
        for d in SKIP {
            assert!(s.contains(&format!("--exclude com.x/{d}")));
            assert!(s.contains(&format!("! -name {d}")));
        }
        assert!(s.contains("chown -R 10200:10200") && s.contains("restorecon -R com.x"));
        assert!(
            !s.contains('\''),
            "it is wrapped in single quotes by `root`"
        );
    }

    #[test]
    fn only_a_package_name_reaches_the_root_commands() {
        assert!(package_name("com.fullykiosk.emm").is_ok());
        for bad in [
            "", ".", "..", "a", "com..x", "com.x/..", "com.x y", "com.x;id", "com.$x",
        ] {
            assert!(package_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn finds_the_device_owner_only_for_that_package() {
        let dump = "x\n  Device Owner: \n    admin=ComponentInfo{com.fullykiosk.emm/de.ozerov.fully.DeviceOwnerReceiver}\n    name=\n";
        assert_eq!(
            device_owner_component(dump, "com.fullykiosk.emm").as_deref(),
            Some("com.fullykiosk.emm/de.ozerov.fully.DeviceOwnerReceiver")
        );
        assert_eq!(device_owner_component(dump, "other.app"), None);
        assert_eq!(device_owner_component("  Device Owner: none\n", "a"), None);
    }
}

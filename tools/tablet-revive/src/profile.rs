//! What the tool needs to know about one tablet, from `devices/<vendor>-<model>/device.toml`.
//! A command that needs it takes `--device` (or `TABLET_DEVICE`), else looks in the folder it works
//! on and its parents, else takes the only device under `devices/`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

const FILE: &str = "device.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The folder the file is in
    #[serde(skip)]
    pub dir: PathBuf,
    pub name: String,
    /// How to reach fastboot by hand, printed when the tool cannot do it
    pub fastboot_keys: String,
    pub usb: Usb,
    soc: Option<Soc>,
    mainline: Option<Mainline>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Usb {
    fastboot: UsbId,
    early_boot: UsbId,
    android: UsbId,
}

/// A `vendor:product` pair, written `1f3a:1010`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct UsbId(pub u16, pub u16);

impl TryFrom<String> for UsbId {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let hex = |p: &str| {
            u16::from_str_radix(p, 16)
                .ok()
                .filter(|_| p.len() == 4 && !p.starts_with('+'))
        };
        text.split_once(':')
            .and_then(|(v, p)| Some(UsbId(hex(v)?, hex(p)?)))
            .ok_or_else(|| format!("{text:?} is not a USB id such as 1f3a:1010"))
    }
}

impl Usb {
    /// The states a tablet shows on USB: id, name, what it means.
    pub fn states(&self) -> [(UsbId, &'static str, &'static str); 3] {
        [
            (
                self.fastboot,
                "fastboot",
                "bootloader fastboot; confirm with `fastboot getvar product` (a hung one does not answer)",
            ),
            (
                self.early_boot,
                "early-boot",
                "boot ROM / early boot; shows at every power-on, repeating means a boot loop",
            ),
            (self.android, "android", "Android running with adb"),
        ]
    }
}

/// Registers and addresses of the SoC.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Soc {
    /// The RTC word the bootloader reads at start
    pub boot_flag: u32,
    /// The value there that means "stay in fastboot"
    pub fastboot_flag: u32,
    pub watchdog: u32,
    /// Where the bootloader runs a kernel from
    pub kernel_load: u32,
}

/// The test kernel of the device's `mainline/` folder.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mainline {
    pub dtb: String,
    /// The folder under `$HOME` (Linux side) with the kernel tree and outputs
    work: String,
    /// The start stub's watcher reads its deadline here
    pub mailbox: u32,
    /// What `card` erases: the SD card, never the internal storage
    pub sd_card: String,
    /// A file that marks the system running from the card
    pub root_marker: String,
    /// Names of the touch controller in `/proc/interrupts`
    pub touch_irq: Vec<String>,
}

impl Mainline {
    /// The variable that overrides the work folder (its name in capitals, `A50=other`) and the
    /// folder to use.
    pub fn work(&self) -> (String, String) {
        let var = self.work.to_ascii_uppercase();
        let folder = std::env::var(&var).unwrap_or_else(|_| self.work.clone());
        (var, folder)
    }
}

impl Profile {
    fn parse(text: &str) -> Result<Profile> {
        let profile: Profile = toml::from_str(text)?;
        if let Some(m) = &profile.mainline {
            // it becomes a variable's name
            ensure!(
                m.work.starts_with(|c: char| c.is_ascii_alphabetic())
                    && m.work
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "mainline.work must be a plain name, not {:?}",
                m.work
            );
        }
        Ok(profile)
    }

    pub fn soc(&self) -> Result<&Soc> {
        self.soc
            .as_ref()
            .with_context(|| format!("{}: {FILE} has no [soc] section", self.name))
    }

    /// Refuses a folder under another device's file: its scripts would get this device's values.
    pub fn owns(&self, dir: &Path) -> Result<()> {
        let dir = std::path::absolute(dir)?;
        if let Some(other) = dir.ancestors().find(|d| d.join(FILE).is_file()) {
            ensure!(
                other.canonicalize()? == self.dir.canonicalize()?,
                "{} belongs to {}, not to {} (--device or TABLET_DEVICE names {})",
                dir.display(),
                other.display(),
                self.dir.display(),
                self.name
            );
        }
        Ok(())
    }

    pub fn mainline(&self) -> Result<&Mainline> {
        self.mainline
            .as_ref()
            .with_context(|| format!("{}: {FILE} has no [mainline] section", self.name))
    }
}

/// The device folder for work in `near`: itself or a parent with the file, else the only device of
/// the nearest `devices/` folder (`_template` and other `_` folders do not count).
fn find(near: &Path) -> Result<PathBuf> {
    let near = std::path::absolute(near)?;
    if let Some(dir) = near.ancestors().find(|d| d.join(FILE).is_file()) {
        return Ok(dir.into());
    }
    for devices in near.ancestors().map(|d| d.join("devices")) {
        let Ok(entries) = std::fs::read_dir(&devices) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('_'))
            .map(|e| e.path())
            .filter(|p| p.join(FILE).is_file())
            .collect();
        found.sort();
        match found.as_slice() {
            [] => {}
            [one] => return Ok(one.clone()),
            many => bail!(
                "several devices, pass --device <folder> or set TABLET_DEVICE:{}",
                many.iter()
                    .map(|p| format!("\n  {}", p.display()))
                    .collect::<String>()
            ),
        }
    }
    bail!(
        "which device? run inside the tablet-revive repository, or pass --device devices/<vendor>-<model>"
    )
}

/// Reads the device file: the one in `device`, else the one found from `near`.
pub fn load(device: Option<&Path>, near: &Path) -> Result<Profile> {
    let dir = match device {
        Some(d) => std::path::absolute(d)?,
        None => find(near)?,
    };
    let path = dir.join(FILE);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut profile = Profile::parse(&text).with_context(|| format!("in {}", path.display()))?;
    profile.dir = dir;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn devices() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../devices")
    }

    /// A typo in a new device's file fails here, in CI.
    #[test]
    fn every_device_file_in_the_repository_loads() {
        let mut seen = 0;
        for entry in std::fs::read_dir(devices()).unwrap().flatten() {
            if entry.path().is_dir() {
                load(Some(&entry.path()), Path::new(".")).unwrap();
                seen += 1;
            }
        }
        assert!(seen >= 2, "the template and at least one device");
    }

    #[test]
    fn a_folder_of_another_device_is_refused() {
        let m9s = devices().join("multilaser-m9s-go");
        let p = load(Some(&m9s), Path::new(".")).unwrap();
        p.owns(&m9s.join("mainline")).unwrap();
        assert!(
            p.owns(&devices().join("_template").join("mainline"))
                .is_err()
        );
    }

    #[test]
    fn refuses_a_typo_and_a_bad_id() {
        let good = include_str!("../../../devices/multilaser-m9s-go/device.toml");
        assert!(Profile::parse(good).is_ok());
        assert!(Profile::parse(&good.replace("kernel_load", "kernel_lod")).is_err());
        assert!(Profile::parse(&good.replace("1f3a:1010", "1f3a-1010")).is_err());
        assert!(Profile::parse(&good.replace("work = \"a50\"", "work = \"a b\"")).is_err());
    }

    #[test]
    fn finds_the_folder_by_parents_then_by_being_the_only_one() {
        let root = std::env::temp_dir().join(format!("tablet-revive-find-{}", std::process::id()));
        let add = |name: &str| {
            let dir = root.join("devices").join(name);
            std::fs::create_dir_all(dir.join("mainline")).unwrap();
            std::fs::write(dir.join(FILE), "").unwrap();
            dir
        };
        let (one, _template) = (add("a-one"), add("_template"));
        assert_eq!(find(&one.join("mainline")).unwrap(), one);
        assert_eq!(find(&root).unwrap(), one, "the template does not count");
        add("b-two");
        assert!(find(&root).unwrap_err().to_string().contains("several"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

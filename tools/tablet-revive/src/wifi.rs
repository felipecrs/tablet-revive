//! Join a Wi-Fi network from the test kernel or the system on the card: the name and password are
//! typed here, and only the derived WPA2 key leaves this program.

use std::io::{Write, stdin, stdout};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::shell::Shell;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A wpa_supplicant network block. Unquoted values are hex, so nothing needs escaping.
fn config(ssid: &str, password: &str) -> Result<String> {
    ensure!(!ssid.is_empty(), "the network name is empty");
    ensure!(
        (8..=63).contains(&password.len()),
        "a WPA password has 8 to 63 characters"
    );
    let mut key = [0; 32];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password.as_bytes(), ssid.as_bytes(), 4096, &mut key);
    Ok(format!(
        "network={{\n\tssid={}\n\tpsk={}\n\tscan_ssid=1\n}}\n",
        hex(ssid.as_bytes()),
        hex(&key)
    ))
}

fn ask() -> Result<String> {
    print!("Wi-Fi network name: ");
    stdout().flush()?;
    let mut ssid = String::new();
    stdin().read_line(&mut ssid)?;
    let password =
        rpassword::prompt_password("Wi-Fi password: ").context("reading the password")?;
    config(ssid.trim_end_matches(['\r', '\n']), &password)
}

/// Runs `<dir>/wifi/join.sh` on the tablet with the network typed here (or saved before), and
/// returns its status. With `save`, only asks and writes the file: no tablet needed.
pub fn join(dir: &Path, save: Option<&Path>, conf: Option<&Path>) -> Result<i32> {
    // read the script before asking, so that a wrong folder fails before anything is typed
    let script = match save {
        Some(_) => String::new(),
        None => {
            let path = dir.join("wifi/join.sh");
            std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?
        }
    };
    let conf = match conf {
        Some(f) => {
            std::fs::read_to_string(f).with_context(|| format!("reading {}", f.display()))?
        }
        None => ask()?,
    };
    if let Some(file) = save {
        std::fs::write(file, conf).with_context(|| format!("writing {}", file.display()))?;
        println!("saved {} (it does not hold the password)", file.display());
        return Ok(0);
    }
    let mut shell = Shell::net(Duration::from_secs(5))?;
    shell.push(conf.as_bytes(), "/wpa.conf")?;
    let (out, status) = shell.run(&script, Duration::from_secs(90))?;
    print!("{out}");
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_the_ieee_test_key() {
        let conf = config("IEEE", "password").unwrap();
        assert!(conf.contains("\tssid=49454545\n"));
        assert!(
            conf.contains(
                "\tpsk=f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e\n"
            )
        );
        assert!(config("IEEE", "short").is_err());
    }
}

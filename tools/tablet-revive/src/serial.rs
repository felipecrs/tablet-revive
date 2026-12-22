//! The test kernel's USB serial shell (the CDC-ACM gadget, `1d6b:0104`): run a shell script on the
//! tablet and get its output and exit status, with no quoting through the host's shell.

use std::io::{ErrorKind, Read, Write};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serialport::{SerialPort, SerialPortType};

const VID: u16 = 0x1d6b;
const PID: u16 = 0x0104;

fn find_port() -> Result<Option<String>> {
    let ports = serialport::available_ports().context("listing serial ports")?;
    Ok(ports.into_iter().find_map(|p| match p.port_type {
        SerialPortType::UsbPort(u) if u.vid == VID && u.pid == PID => Some(p.port_name),
        _ => None,
    }))
}

/// The port of the test kernel's gadget, waiting up to `wait` for it to appear.
pub fn wait_port(wait: Duration) -> Result<String> {
    let start = Instant::now();
    loop {
        if let Some(port) = find_port()? {
            return Ok(port);
        }
        if start.elapsed() >= wait {
            bail!(
                "no test-kernel serial port (1d6b:0104) after {} s: is the test kernel running? \
                 Its session ends by itself after WATCH_SECONDS",
                wait.as_secs()
            );
        }
        sleep(Duration::from_millis(500));
    }
}

pub struct Shell {
    port: Box<dyn SerialPort>,
    nonce: u32,
}

/// A number that makes this run's markers differ from any left over in the port's buffer.
fn seed() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos())
}

/// The text between the `@@B<n>` line and the `@@E<n> <status>` line, and the status.
fn parse_reply(buf: &str, n: u32) -> Option<(String, i32)> {
    let (begin, end) = (format!("@@B{n}"), format!("@@E{n} "));
    let mut lines = buf.split_inclusive('\n');
    lines.find(|l| l.trim_end().ends_with(&begin))?;
    let mut out = String::new();
    for line in lines {
        let text = line.trim_end_matches(['\r', '\n']);
        if let Some(status) = text.strip_prefix(&end) {
            // a partial number (no newline yet) is not the end
            return line
                .ends_with('\n')
                .then(|| status.trim().parse().ok().map(|s| (out, s)))?;
        }
        out.push_str(text);
        out.push('\n');
    }
    None
}

impl Shell {
    pub fn open(name: &str) -> Result<Shell> {
        let mut port = serialport::new(name, 115_200)
            .timeout(Duration::from_millis(100))
            .open()
            .with_context(|| format!("opening {name} (is another program holding it?)"))?;
        port.write_data_terminal_ready(true)?;
        port.write_request_to_send(true)?;
        // Ctrl-C drops a half-typed line (an open quote would swallow everything after it);
        // no echo and no prompt, so that the reply holds only what the script printed.
        port.write_all(b"\x03\nstty -echo; PS1=; PS2=\n")?;
        sleep(Duration::from_millis(300));
        port.clear(serialport::ClearBuffer::Input)?;
        Ok(Shell {
            port,
            nonce: seed(),
        })
    }

    pub fn run(&mut self, script: &str, timeout: Duration) -> Result<(String, i32)> {
        self.run_watching(script, timeout, |_| {})
    }

    /// Like `run`, and calls `seen` with everything received so far about ten times a second.
    pub fn run_watching(
        &mut self,
        script: &str,
        timeout: Duration,
        mut seen: impl FnMut(&str),
    ) -> Result<(String, i32)> {
        self.nonce = self.nonce.wrapping_add(1);
        let n = self.nonce;
        // printf assembles each marker, so the typed line itself never contains it
        let text = format!(
            "printf '%s%s\\n' @@B {n}\n{}\nprintf '%s%s %d\\n' @@E {n} $?\n",
            script.replace('\r', "").trim_end()
        );
        self.port
            .write_all(text.as_bytes())
            .context("writing to the serial port")?;
        let start = Instant::now();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match self.port.read(&mut chunk) {
                Ok(len) => buf.extend_from_slice(&chunk[..len]),
                Err(e) if e.kind() == ErrorKind::TimedOut => {}
                Err(e) => return Err(e).context("reading the serial port (did the tablet reset?)"),
            }
            let so_far = String::from_utf8_lossy(&buf);
            seen(&so_far);
            if let Some(reply) = parse_reply(&so_far, n) {
                return Ok(reply);
            }
            if start.elapsed() >= timeout {
                let _ = self.port.write_all(b"\x03\n");
                bail!(
                    "no end of output after {} s; received so far:\n{so_far}",
                    timeout.as_secs()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_is_what_lies_between_the_markers() {
        let buf = "noise\r\n@@B7\r\nLinux 7.4.0\r\nsecond\r\n@@E7 3\r\n";
        assert_eq!(
            parse_reply(buf, 7),
            Some(("Linux 7.4.0\nsecond\n".into(), 3))
        );
        assert_eq!(
            parse_reply("@@B7\r\n@@E7 0\r\n", 7),
            Some((String::new(), 0))
        );
    }

    #[test]
    fn unfinished_or_foreign_replies_are_not_complete() {
        assert_eq!(parse_reply("@@B7\r\nout\r\n", 7), None);
        assert_eq!(parse_reply("@@B7\r\nout\r\n@@E7 1", 7), None);
        assert_eq!(parse_reply("@@B6\r\nout\r\n@@E6 0\r\n", 7), None);
    }
}

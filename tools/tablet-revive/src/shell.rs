//! The test kernel's root shell, over the USB network (TCP 172.16.42.1:2323) or, without it, the
//! USB serial gadget (`1d6b:0104`): run a script and get its output and exit status, with no
//! quoting through the host's shell. Files go over the network only; a tty would mangle them.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use serialport::SerialPortType;
use sha1::{Digest, Sha1};

const VID: u16 = 0x1d6b;
const PID: u16 = 0x0104;
const NET: ([u8; 4], u16) = ([172, 16, 42, 1], 2323);

trait Link: Read + Write {}
impl<T: Read + Write> Link for T {}

pub struct Shell {
    link: Box<dyn Link>,
    net: bool,
    nonce: u32,
}

/// A number that makes this run's markers differ from any left over in the buffer.
fn seed() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos())
}

fn serial_port() -> Result<Option<String>> {
    let ports = serialport::available_ports().context("listing serial ports")?;
    Ok(ports.into_iter().find_map(|p| match p.port_type {
        SerialPortType::UsbPort(u) if u.vid == VID && u.pid == PID => Some(p.port_name),
        _ => None,
    }))
}

fn tcp() -> Option<TcpStream> {
    let stream =
        TcpStream::connect_timeout(&SocketAddr::from(NET), Duration::from_millis(700)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .ok()?;
    Some(stream)
}

/// The text between the `@@B<n>` line and the `@@E<n> <status>` line, and the status. The shell
/// prints a newline of its own before the end marker, so output that lacks one is not glued to it.
fn parse_reply(buf: &str, n: u32) -> Option<(String, i32)> {
    if !buf.contains(&format!("@@E{n} ")) {
        return None;
    }
    let text = buf.replace("\r\n", "\n");
    let begin = format!("@@B{n}\n");
    let start = text.find(&begin)? + begin.len();
    let end = format!("\n@@E{n} ");
    let at = start + text[start..].find(&end)?;
    // a partial number (no newline yet) is not the end
    let status = text[at + end.len()..]
        .split_once('\n')?
        .0
        .trim()
        .parse()
        .ok()?;
    Some((text[start..at].into(), status))
}

impl Shell {
    fn new(link: Box<dyn Link>, net: bool) -> Shell {
        Shell {
            link,
            net,
            nonce: seed(),
        }
    }

    fn serial(name: &str) -> Result<Shell> {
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
        Shell::new(Box::new(port), false)
            .answering()
            .with_context(|| format!("nothing on the tablet answers on {name}"))
    }

    /// The shell, once it ran a command: a serial port can show up before anything reads it (a
    /// system still starting), and writes to it then fail or go nowhere.
    fn answering(mut self) -> Result<Shell> {
        self.run("true", Duration::from_secs(5))?;
        Ok(self)
    }

    /// The network shell if it answers, else the serial one, waiting up to `wait` for either.
    /// Giving `port` means that serial port and no network.
    pub fn connect(port: Option<&str>, wait: Duration) -> Result<Shell> {
        let start = Instant::now();
        loop {
            if port.is_none()
                && let Some(stream) = tcp()
            {
                return Ok(Shell::new(Box::new(stream), true));
            }
            let found = match port {
                Some(name) => Some(name.to_string()),
                None => serial_port()?,
            };
            if let Some(name) = found {
                match Shell::serial(&name) {
                    Ok(shell) => return Ok(shell),
                    Err(e) if start.elapsed() >= wait => return Err(e),
                    Err(_) => {}
                }
            }
            if start.elapsed() >= wait {
                bail!(
                    "no test kernel after {} s (neither 172.16.42.1:2323 nor a 1d6b:0104 serial \
                     port): its session ends by itself after WATCH_SECONDS",
                    wait.as_secs()
                );
            }
            sleep(Duration::from_millis(500));
        }
    }

    /// The network shell only, waiting up to `wait` for it.
    pub fn net(wait: Duration) -> Result<Shell> {
        let start = Instant::now();
        loop {
            if let Some(stream) = tcp() {
                return Ok(Shell::new(Box::new(stream), true));
            }
            if start.elapsed() >= wait {
                bail!(
                    "172.16.42.1:2323 did not answer in {} s: is the test kernel running, and did \
                     the PC get an address from it?",
                    wait.as_secs()
                );
            }
            sleep(Duration::from_millis(500));
        }
    }

    /// Read into `buf` until `done(buf)` gives a value; `seen` gets everything so far each round.
    fn read_until<T>(
        &mut self,
        buf: &mut Vec<u8>,
        timeout: Duration,
        mut seen: impl FnMut(&str),
        done: impl Fn(&str) -> Option<T>,
    ) -> Result<T> {
        let start = Instant::now();
        let mut chunk = [0u8; 4096];
        loop {
            match self.link.read(&mut chunk) {
                Ok(0) => bail!("the tablet closed the connection (did it reset?)"),
                Ok(len) => buf.extend_from_slice(&chunk[..len]),
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
                Err(e) => return Err(e).context("reading from the tablet (did it reset?)"),
            }
            let so_far = String::from_utf8_lossy(buf);
            seen(&so_far);
            if let Some(value) = done(&so_far) {
                return Ok(value);
            }
            if start.elapsed() >= timeout {
                if !self.net {
                    let _ = self.link.write_all(b"\x03\n");
                }
                bail!(
                    "no end of output after {} s; received so far:\n{so_far}",
                    timeout.as_secs()
                );
            }
        }
    }

    pub fn run(&mut self, script: &str, timeout: Duration) -> Result<(String, i32)> {
        self.run_watching(script, timeout, |_| {})
    }

    /// Like `run`, and calls `seen` with everything received so far about ten times a second.
    pub fn run_watching(
        &mut self,
        script: &str,
        timeout: Duration,
        seen: impl FnMut(&str),
    ) -> Result<(String, i32)> {
        self.nonce = self.nonce.wrapping_add(1);
        let n = self.nonce;
        // printf assembles each marker, so the typed line itself never contains it
        // a subshell, so that `exit` or `set -e` in the script ends only the script
        let text = format!(
            "printf '%s%s\\n' @@B {n}\n(\n{}\n)\nprintf '\\n%s%s %d\\n' @@E {n} $?\n",
            script.replace('\r', "").trim_end()
        );
        self.link
            .write_all(text.as_bytes())
            .context("writing to the tablet")?;
        self.read_until(&mut Vec::new(), timeout, seen, |s| parse_reply(s, n))
    }

    /// Streams exactly `data` into the standard input of the command `sink` on the tablet.
    fn send(&mut self, data: &[u8], sink: &str, timeout: Duration) -> Result<()> {
        ensure!(
            self.net,
            "files go over the network only (a serial tty would mangle them)"
        );
        self.nonce = self.nonce.wrapping_add(1);
        let n = self.nonce;
        // the data is sent only once the shell has read this command, so it cannot swallow it
        // `cat` drains what `sink` did not take (a bad path, a full disk): anything left over
        // would be read by the shell and run as commands. One line, so that the shell has read
        // all of it before the first byte of data arrives.
        let command = format!(
            "printf '%s%s\\n' @@B {n}\nprintf '%s%s\\n' @@R {n}; head -c {} | \
             {{ {sink}; s=$?; cat >/dev/null; (exit $s); }}; printf '\\n%s%s %d\\n' @@E {n} $?\n",
            data.len()
        );
        self.link.write_all(command.as_bytes())?;
        let mut buf = Vec::new();
        let ready = format!("@@R{n}\n");
        self.read_until(
            &mut buf,
            timeout,
            |_| {},
            |s| s.contains(&ready).then_some(()),
        )?;
        self.link.write_all(data).context("sending the data")?;
        let (out, status) = self.read_until(&mut buf, timeout, |_| {}, |s| parse_reply(s, n))?;
        ensure!(status == 0, "writing failed on the tablet: {out}");
        Ok(())
    }

    /// Compares the SHA-1 of `data` with what `read` prints on the tablet (sha1sum's output).
    fn verify(&mut self, data: &[u8], read: &str, timeout: Duration) -> Result<()> {
        let want: String = Sha1::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let (sum, status) = self.run(read, timeout)?;
        ensure!(
            status == 0 && sum.contains(&want),
            "it arrived damaged: {sum}"
        );
        Ok(())
    }

    /// Copy `data` to the file `remote` on the tablet and check its SHA-1 there.
    pub fn push(&mut self, data: &[u8], remote: &str) -> Result<()> {
        ensure!(!remote.contains('\''), "no quote in the remote path");
        ensure!(
            remote.starts_with('/'),
            "{remote} is not a path on the tablet: Git Bash rewrote it, or it does not start with / \
             (set MSYS_NO_PATHCONV=1)"
        );
        let timeout = Duration::from_secs(30 + data.len() as u64 / 1_000_000);
        self.send(data, &format!("cat > '{remote}'"), timeout)?;
        self.verify(data, &format!("sha1sum '{remote}'"), timeout)
    }

    /// Write a disk image to the SD card, compressed on the way, then read it back from the card
    /// itself and compare. An eMMC has the same kind of name, so the kernel is asked what it is.
    pub fn write_image(&mut self, image: &[u8], device: &str) -> Result<()> {
        let name = mmc_disk(device)?;
        let (kind, _) = self.run(
            &format!("cat /sys/class/block/{name}/device/type"),
            Duration::from_secs(20),
        )?;
        ensure!(
            kind.trim() == "SD",
            "{device} is not an SD card (the kernel says {:?}); nothing was written",
            kind.trim()
        );
        let (read_only, _) = self.run(
            &format!("cat /sys/class/block/{name}/ro"),
            Duration::from_secs(20),
        )?;
        ensure!(
            read_only.trim() == "0",
            "{device} is read-only (a worn card locks itself for good: replace it); nothing was written"
        );
        let (_, mounted) = self.run(
            &format!("grep -q '^{device}' /proc/mounts"),
            Duration::from_secs(20),
        )?;
        ensure!(mounted != 0, "{device} is in use (mounted) on the tablet");
        self.write_block(image, device)?;
        self.run(
            &format!("blockdev --rereadpt '{device}'"),
            Duration::from_secs(30),
        )?;
        Ok(())
    }

    /// Write `image` to a block device, compressed on the way, then read it back and compare.
    pub fn write_block(&mut self, image: &[u8], device: &str) -> Result<()> {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(image)?;
        let gz = gz.finish()?;
        let timeout = Duration::from_secs(120 + image.len() as u64 / 2_000_000);
        self.send(&gz, &format!("gunzip -c > '{device}'"), timeout)?;
        // read from the card, not the page cache
        let read = format!(
            "sync; echo 3 > /proc/sys/vm/drop_caches; head -c {} '{device}' | sha1sum",
            image.len()
        );
        self.verify(image, &read, timeout)
    }
}

/// `mmcblk<N>` from `/dev/mmcblk<N>`: a whole disk, never `boot0`, `rpmb` or a partition.
fn mmc_disk(device: &str) -> Result<&str> {
    device
        .strip_prefix("/dev/")
        .filter(|name| {
            name.strip_prefix("mmcblk")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .with_context(|| format!("only an SD card (/dev/mmcblk<N>), not {device}"))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn only_a_whole_mmc_disk_can_be_written() {
        assert_eq!(mmc_disk("/dev/mmcblk0").unwrap(), "mmcblk0");
        for bad in [
            "/dev/mmcblk0boot0",
            "/dev/mmcblk0p1",
            "/dev/mmcblk0rpmb",
            "/dev/mmcblk<N>",
            "/dev/mmcblk",
            "/dev/sda",
            "/dev/mmcblk0';reboot;'",
        ] {
            assert!(mmc_disk(bad).is_err(), "{bad}");
        }
    }

    /// A tablet whose disk is an eMMC: it answers a command with `MMC` and keeps what it was sent.
    struct Emmc {
        sent: Rc<RefCell<String>>,
        reply: std::collections::VecDeque<u8>,
    }

    impl Write for Emmc {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let text = String::from_utf8_lossy(buf);
            if let Some((_, rest)) = text.split_once("@@B ") {
                let n = rest.split_whitespace().next().unwrap_or_default();
                self.reply
                    .extend(format!("@@B{n}\nMMC\n\n@@E{n} 0\n").into_bytes());
            }
            self.sent.borrow_mut().push_str(&text);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Read for Emmc {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reply.read(buf)
        }
    }

    #[test]
    fn nothing_is_written_to_a_disk_that_is_not_an_sd_card() {
        let sent = Rc::new(RefCell::new(String::new()));
        let tablet = Emmc {
            sent: sent.clone(),
            reply: Default::default(),
        };
        let mut shell = Shell::new(Box::new(tablet), true);
        let error = shell.write_image(b"image", "/dev/mmcblk0").unwrap_err();
        assert!(error.to_string().contains("not an SD card"), "{error}");
        assert!(!sent.borrow().contains("gunzip"));
    }

    /// A serial port whose other end nothing reads yet.
    struct Unread;

    impl Write for Unread {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Read for Unread {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(ErrorKind::TimedOut.into())
        }
    }

    #[test]
    fn a_port_that_nothing_answers_on_is_not_a_shell() {
        assert!(Shell::new(Box::new(Unread), false).answering().is_err());
    }

    #[test]
    fn reply_is_what_lies_between_the_markers() {
        let buf = "noise\r\n@@B7\r\nLinux 7.4.0\r\nsecond\r\n\r\n@@E7 3\r\n";
        assert_eq!(
            parse_reply(buf, 7),
            Some(("Linux 7.4.0\nsecond\n".into(), 3))
        );
        assert_eq!(parse_reply("@@B7\n\n@@E7 0\n", 7), Some((String::new(), 0)));
        // output without a final newline, such as a device tree property
        assert_eq!(
            parse_reply("@@B7\nA50\n@@E7 0\n", 7),
            Some(("A50".into(), 0))
        );
    }

    #[test]
    fn unfinished_or_foreign_replies_are_not_complete() {
        assert_eq!(parse_reply("@@B7\nout\n", 7), None);
        assert_eq!(parse_reply("@@B7\nout\n\n@@E7 1", 7), None);
        assert_eq!(parse_reply("@@B6\nout\n\n@@E6 0\n", 7), None);
    }
}

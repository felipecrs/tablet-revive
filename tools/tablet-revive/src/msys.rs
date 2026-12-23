//! Git Bash turns an argument like `/dev/x.ko` into `C:/Program Files/Git/dev/x.ko` before a
//! Windows program sees it. Turn the arguments that name something on the tablet back.

use std::process::Command;

pub fn unmangle(arg: String) -> String {
    if std::env::var_os("MSYSTEM").is_none() || arg.as_bytes().get(1) != Some(&b':') {
        return arg;
    }
    let windows = |posix: &str| {
        let out = Command::new("cygpath").args(["-m", posix]).output().ok()?;
        let dir = String::from_utf8(out.stdout).ok()?;
        Some(dir.trim().trim_end_matches('/').to_string()).filter(|d| !d.is_empty())
    };
    // the most specific folder first: /tmp is not under the root, /bin is Git Bash's /usr/bin
    let roots = [
        (windows("/bin"), None),
        (windows("/tmp"), Some("/tmp")),
        (windows("/"), Some("")),
    ];
    restore(&arg, &roots).unwrap_or(arg)
}

/// `arg` with the Windows folder that starts it replaced by that folder's name in Git Bash.
/// Without a name, only the rest: `/bin` and `/usr/bin` look the same by now, so a program keeps
/// its name alone, for the tablet's `PATH` to find.
fn restore(arg: &str, roots: &[(Option<String>, Option<&str>)]) -> Option<String> {
    roots.iter().find_map(|(windows, posix)| {
        let rest = arg.strip_prefix(windows.as_deref()?)?;
        let Some(posix) = posix else {
            return rest.strip_prefix('/').map(String::from);
        };
        let whole = rest.is_empty() && !posix.is_empty();
        (whole || rest.starts_with('/')).then(|| format!("{posix}{rest}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_the_tablet_path_back() {
        let roots = [
            (Some("C:/Program Files/Git/usr/bin".to_string()), None),
            (
                Some("C:/Users/x/AppData/Local/Temp".to_string()),
                Some("/tmp"),
            ),
            (Some("C:/Program Files/Git".to_string()), Some("")),
        ];
        let back = |arg| restore(arg, &roots);
        assert_eq!(
            back("C:/Program Files/Git/dev/x.ko").as_deref(),
            Some("/dev/x.ko")
        );
        assert_eq!(
            back("C:/Users/x/AppData/Local/Temp/y").as_deref(),
            Some("/tmp/y")
        );
        assert_eq!(
            back("C:/Users/x/AppData/Local/Temp").as_deref(),
            Some("/tmp")
        );
        assert_eq!(
            back("C:/Program Files/Git/usr/bin/ls -l").as_deref(),
            Some("ls -l")
        );
        // a real Windows path is none of the tablet's business
        assert_eq!(back("C:/Program Files/GitHub/x"), None);
        assert_eq!(back("D:/dev/x.ko"), None);
    }
}

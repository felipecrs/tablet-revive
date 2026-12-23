//! `lock <name> -- command`, run for real with its lock files in a folder of its own: the real ones
//! are shared with whoever is using the tablet.

use std::process::Command;

const TOOL: &str = env!("CARGO_BIN_EXE_tablet-revive");

#[test]
fn the_tablet_is_free_again_when_the_command_ends_even_in_failure() {
    let tmp = std::env::temp_dir().join(format!("tablet-revive-lock-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let tool = |args: &[&str]| {
        let out = Command::new(TOOL)
            .args(args)
            .envs(["TMP", "TEMP", "TMPDIR"].map(|name| (name, &tmp)))
            .env_remove("TABLET_OWNER")
            .env_remove("TABLET_HELD")
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    let free = || tool(&["lock"]).1.starts_with("free");

    // stdout is the command's alone
    let (status, out, _) = tool(&["lock", "t", "--", TOOL, "lock"]);
    assert_eq!(status, Some(0));
    assert!(out.starts_with("held by t"), "{out}");
    assert!(free());

    // the command runs as the holder: `push` gets as far as reading its file
    let (_, _, err) = tool(&["lock", "t", "--", TOOL, "push", "no-such-file", "/x"]);
    assert!(err.contains("reading no-such-file"), "{err}");

    // a lock inside a lock leaves the unlocking to the outer one
    let (_, _, err) = tool(&["lock", "t", "--", TOOL, "lock", "t", "--", TOOL, "lock"]);
    assert_eq!(err.lines().filter(|l| *l == "free").count(), 1, "{err}");

    // clap's own failure, status 2, comes through
    let (status, ..) = tool(&["lock", "t", "--", TOOL, "no-such-command"]);
    assert_eq!(status, Some(2));
    assert!(free());

    // a command that cannot even start
    let (status, ..) = tool(&["lock", "t", "--", "no-such-program-anywhere"]);
    assert_eq!(status, Some(1));
    assert!(free());
    std::fs::remove_dir_all(&tmp).unwrap();
}

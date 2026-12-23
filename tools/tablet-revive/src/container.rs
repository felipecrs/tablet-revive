//! Running things in Docker, so that nothing but Docker is installed: Linux's `docker`, or the one
//! inside WSL on Windows.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use sha1::{Digest, Sha1};

const ZWORD: &str = include_str!("../docker/zword.Dockerfile");
const GHIDRA: &str = include_str!("../docker/ghidra.Dockerfile");
const DUMP_DECOMP: &str = include_str!("../../kernel-reading/DumpDecomp.java");

/// A command in the Linux side: itself on Linux, through `wsl.exe` on Windows.
pub fn linux(program: &str) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("wsl.exe");
        c.args(["-e", program]);
        c
    } else {
        Command::new(program)
    }
}

/// The output of a Linux command, trimmed.
pub fn linux_output(program: &str, args: &[&str]) -> Result<String> {
    let out = linux(program)
        .args(args)
        .output()
        .with_context(|| format!("running {program}"))?;
    ensure!(
        out.status.success(),
        "{program} {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim().into())
}

/// The path the Linux side sees for a host path.
pub fn guest_path(path: &Path) -> Result<String> {
    let full = std::path::absolute(path)?;
    let text = full.to_str().context("the path is not UTF-8")?;
    if cfg!(windows) {
        linux_output("wslpath", &["-a", "-u", text])
    } else {
        Ok(text.into())
    }
}

/// Builds the image of an embedded Dockerfile once; the tag is the file's hash.
fn image(name: &str, dockerfile: &str) -> Result<String> {
    let hash: String = Sha1::digest(dockerfile)
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect();
    let tag = format!("{name}:{hash}");
    let present = linux("docker")
        .args(["image", "inspect", &tag])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("running docker: is Docker installed (in WSL on Windows)?")?;
    if !present.success() {
        eprintln!("building the {name} image (first use)...");
        let mut build = linux("docker")
            .args(["build", "-q", "-t", &tag, "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        build
            .stdin
            .take()
            .context("no stdin")?
            .write_all(dockerfile.as_bytes())?;
        ensure!(build.wait()?.success(), "building the {name} image failed");
    }
    Ok(tag)
}

#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
pub enum Decompiler {
    /// zword, then Ghidra too when zword's answer has gaps
    Auto,
    Zword,
    Ghidra,
}

/// What shows that zword's C is incomplete: instructions it could not model, registers it lost,
/// ARM32 arguments without their debug-info types, or no function body at all.
fn has_gaps(c: &str) -> bool {
    ["__opaque", "unknown_", "(uint32_t arm_r"]
        .iter()
        .any(|mark| c.contains(mark))
        || !c.contains("{\n")
}

/// A binary mounted read-only at `/in`, and a folder for results at `/store`, without a network.
struct Input {
    dir: String,
    name: String,
    store: std::path::PathBuf,
}

impl Input {
    fn new(file: &Path) -> Result<Input> {
        ensure!(file.is_file(), "{} is not a file", file.display());
        let full = std::path::absolute(file)?;
        let store = std::env::temp_dir().join("tablet-revive-decompile");
        std::fs::create_dir_all(&store)?;
        Ok(Input {
            dir: guest_path(full.parent().context("no parent folder")?)?,
            name: full
                .file_name()
                .and_then(|n| n.to_str())
                .context("no file name")?
                .into(),
            store,
        })
    }

    fn run(&self, tag: &str, program: &[&str]) -> Result<std::process::Output> {
        let mounts = [
            format!("{}:/in:ro", self.dir),
            format!("{}:/store", guest_path(&self.store)?),
        ];
        linux("docker")
            .args(["run", "--rm", "--network", "none", "-e", "HOME=/tmp"])
            .args(["-v", &mounts[0], "-v", &mounts[1], tag])
            .args(program)
            .output()
            .context("running docker")
    }
}

fn zword(input: &Input, function: &str) -> Result<String> {
    let tag = image("tablet-revive-zword", ZWORD)?;
    // zword keeps its analysis in the store, so asking again about the same binary is instant
    let file = format!("/in/{}", input.name);
    let out = input.run(
        &tag,
        &[
            "zword",
            "decompile",
            "--store",
            "/store/zword",
            "--budget-ms",
            "60000",
            "--text",
            &file,
            function,
        ],
    )?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        text.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    Ok(text)
}

fn ghidra(input: &Input, function: &str) -> Result<String> {
    let tag = image("tablet-revive-ghidra", GHIDRA)?;
    let scripts = input.store.join("scripts");
    std::fs::create_dir_all(&scripts)?;
    std::fs::write(scripts.join("DumpDecomp.java"), DUMP_DECOMP)?;
    // one per process: two agents may decompile at once
    let name = format!("ghidra-{}.c", std::process::id());
    let result = input.store.join(&name);
    let _ = std::fs::remove_file(&result);
    let file = format!("/in/{}", input.name);
    let out = input.run(
        &tag,
        &[
            "/opt/ghidra/support/analyzeHeadless",
            "/tmp",
            "p",
            "-import",
            &file,
            "-scriptPath",
            "/store/scripts",
            "-postScript",
            "DumpDecomp.java",
            &format!("/store/{name}"),
            function,
        ],
    )?;
    let c = std::fs::read_to_string(&result).with_context(|| {
        format!(
            "Ghidra wrote nothing:\n{}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    let _ = std::fs::remove_file(&result);
    c
}

/// Prints `function` of a binary as C. Neither decompiler is ground truth: with `Auto`, Ghidra's
/// version follows whenever zword's has gaps, so the two can be compared.
pub fn decompile(file: &Path, function: &str, with: Decompiler) -> Result<()> {
    let input = Input::new(file)?;
    let mut first = None;
    if with != Decompiler::Ghidra {
        let c = zword(&input, function)?;
        println!("// ==== zword\n{c}");
        first = Some(c);
    }
    if with == Decompiler::Ghidra
        || (with == Decompiler::Auto && first.is_some_and(|c| has_gaps(&c)))
    {
        println!("// ==== Ghidra\n{}", ghidra(&input, function)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_send_the_question_on_to_ghidra() {
        assert!(!has_gaps("int sum(dev *d)\n{\n  return d->id;\n}\n"));
        assert!(has_gaps(
            "uint32_t f() {\n    __opaque(\"x\", memory);\n}\n"
        ));
        assert!(has_gaps(
            "uint32_t sum(uint32_t arm_r0) {\n    return 0;\n}\n"
        ));
        assert!(has_gaps("status: not_found\n"));
    }
}

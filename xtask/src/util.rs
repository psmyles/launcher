//! Shared helpers: the workspace root, running commands with an echo, and flag parsing.

use std::path::PathBuf;
use std::process::Command;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf()
}

/// Run a command from the workspace root, echoing it; an error names the command.
pub fn run(cmd: &mut Command) -> Result<(), String> {
    cmd.current_dir(root());
    let shown = format!("{cmd:?}").replace('"', "");
    eprintln!("  $ {shown}");
    let status = cmd
        .status()
        .map_err(|e| format!("could not start `{shown}`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{shown}` failed ({status})"))
    }
}

pub fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// A section header in the output.
pub fn step(name: &str) {
    eprintln!("\n== {name}");
}

/// `--name value` from a flag list.
pub fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

pub fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

/// The release launcher binary.
pub fn launcher_exe() -> PathBuf {
    root()
        .join("target")
        .join("release")
        .join(format!("launcher{}", std::env::consts::EXE_SUFFIX))
}

/// The release updater binary, installed beside the launcher (crates/launcher-update).
pub fn updater_exe() -> PathBuf {
    root()
        .join("target")
        .join("release")
        .join(format!("launcher-update{}", std::env::consts::EXE_SUFFIX))
}

/// The release build (the launcher and its updater), after redrawing the .ico if the artwork
/// changed.
pub fn build_release_launcher() -> Result<(), String> {
    crate::icons::ico_step()?;
    step("release build");
    run(cargo().args([
        "build",
        "--release",
        "-p",
        "launcher",
        "-p",
        "launcher-update",
    ]))?;
    if cfg!(windows) {
        step("no DLL C runtime (.cargo/config.toml)");
        no_dll_crt(&launcher_exe())?;
        no_dll_crt(&updater_exe())?;
    }
    Ok(())
}

/// The DLLs a Windows binary must not import: the C and C++ runtimes, which a clean machine
/// doesn't have (`.cargo/config.toml` links them statically).
const DLL_CRT: &[&str] = &["msvcp140", "vcruntime140", "api-ms-win-crt-"];

/// Fails if `exe` imports a runtime DLL. An import names its DLL in plain ASCII, so a search of the
/// file's bytes finds one without parsing the import table.
fn no_dll_crt(exe: &std::path::Path) -> Result<(), String> {
    let bytes = std::fs::read(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let lower = bytes.to_ascii_lowercase();
    let found: Vec<&str> = DLL_CRT
        .iter()
        .copied()
        .filter(|name| lower.windows(name.len()).any(|w| w == name.as_bytes()))
        .collect();
    if found.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} imports the DLL C runtime ({}), which a clean machine doesn't have: is \
             `-C target-feature=+crt-static` missing (a RUSTFLAGS variable replaces \
             .cargo/config.toml's)?",
            exe.display(),
            found.join(", ")
        ))
    }
}

//! udev rules granting the desktop user access to hidraw nodes, and the privileged helper that
//! installs them.
//!
//! Security model:
//! * access is granted with `TAG+="uaccess"` only: logind/elogind gives the user of the active
//!   seat an ACL on the node. No `MODE="0666"`, no `chmod a+w`, ever;
//! * the only root action is [`helper_main`], started through `pkexec`. It takes no input
//!   besides a fixed verb, regenerates the rules itself, checks them line by line against an
//!   allow-list, writes one fixed path and runs `udevadm` directly (no shell).

use crate::registry;
use crate::tr;
use anyhow::{anyhow, bail, Context, Result};
use std::io::Write;
use std::path::Path;

pub const RULES_PATH: &str = "/etc/udev/rules.d/70-openmkey.rules";
const RULES_TMP: &str = "/etc/udev/rules.d/.70-openmkey.rules.tmp";
const UDEVADM: [&str; 4] = [
    "/usr/bin/udevadm",
    "/bin/udevadm",
    "/usr/sbin/udevadm",
    "/sbin/udevadm",
];
const PKEXEC: [&str; 2] = ["/usr/bin/pkexec", "/bin/pkexec"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UdevOptions {
    /// Allow software macro playback through /dev/uinput.
    pub uinput: bool,
}

const HEAD: [&str; 6] = [
    "# OpenMKey: access for the logged-in user to configurable HID devices.",
    "# Generated file. TAG+=\"uaccess\" lets systemd-logind / elogind give the user of the",
    "# active session access to these nodes, nobody else (no world-writable mode).",
    "",
    "ACTION==\"remove\", GOTO=\"openmkey_end\"",
    "SUBSYSTEM!=\"hidraw\", GOTO=\"openmkey_uinput\"",
];
const VIAL: &str = "KERNEL==\"hidraw*\", ATTRS{serial}==\"*vial:f64c2b3c*\", TAG+=\"uaccess\"";
const UINPUT: &str =
    "KERNEL==\"uinput\", SUBSYSTEM==\"misc\", TAG+=\"uaccess\", OPTIONS+=\"static_node=uinput\"";
const LABEL_UINPUT: &str = "LABEL=\"openmkey_uinput\"";
const LABEL_END: &str = "LABEL=\"openmkey_end\"";

fn vendor_line(vid: u16) -> String {
    format!("KERNEL==\"hidraw*\", ATTRS{{idVendor}}==\"{vid:04x}\", TAG+=\"uaccess\"")
}

pub fn generate(opts: UdevOptions) -> String {
    let mut s = String::new();
    for l in HEAD {
        s.push_str(l);
        s.push('\n');
    }
    s.push('\n');
    for vid in registry::udev_vids() {
        // Vendor names come from the built-in registry; keep comments plain ASCII-safe text.
        let name: String = registry::vendor_name(vid)
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        s.push_str(&format!("# {name}\n{}\n", vendor_line(vid)));
    }
    s.push_str("\n# Vial keyboards (serial number carries the Vial magic)\n");
    s.push_str(VIAL);
    s.push_str("\n\n");
    s.push_str(LABEL_UINPUT);
    s.push('\n');
    if opts.uinput {
        s.push_str("# Software macro playback (virtual keyboard / mouse)\n");
        s.push_str(UINPUT);
        s.push('\n');
    }
    s.push_str(LABEL_END);
    s.push('\n');
    s
}

/// Line-by-line allow-list check of a rules file. Anything that is not one of the exact lines
/// OpenMKey generates is refused (no MODE, RUN, PROGRAM, GROUP, OWNER, IMPORT…).
pub fn validate(rules: &str) -> Result<()> {
    if rules.len() > 64 * 1024 {
        bail!("rules file too large");
    }
    let allowed = |l: &str| -> bool {
        if l.is_empty() || HEAD.contains(&l) || [VIAL, UINPUT, LABEL_UINPUT, LABEL_END].contains(&l)
        {
            return true;
        }
        if let Some(c) = l.strip_prefix("# ") {
            return !c.contains(['\0', '\r']) && !c.chars().any(char::is_control);
        }
        // KERNEL=="hidraw*", ATTRS{idVendor}=="xxxx", TAG+="uaccess" with 4 lowercase hex digits.
        if let Some(rest) = l.strip_prefix("KERNEL==\"hidraw*\", ATTRS{idVendor}==\"") {
            if let Some(vid) = rest.strip_suffix("\", TAG+=\"uaccess\"") {
                return vid.len() == 4
                    && vid
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            }
        }
        false
    };
    for (n, line) in rules.lines().enumerate() {
        if !allowed(line) {
            bail!("line {} refused: {line:?}", n + 1);
        }
    }
    if !rules.lines().any(|l| l == LABEL_END) {
        bail!("missing end label");
    }
    Ok(())
}

pub fn installed() -> Option<String> {
    std::fs::read_to_string(RULES_PATH).ok()
}

/// Are the installed rules exactly what this version would install?
pub fn is_current(opts: UdevOptions) -> bool {
    installed().is_some_and(|r| r == generate(opts))
}

fn first_existing(paths: &[&'static str]) -> Option<&'static str> {
    paths.iter().copied().find(|p| Path::new(p).is_file())
}

/// Executable to hand to pkexec: the AppImage file itself (root cannot enter the user's FUSE
/// mount), or the current binary outside an AppImage.
fn helper_executable() -> Result<std::path::PathBuf> {
    if let Some(a) = std::env::var_os("APPIMAGE").filter(|a| Path::new(a).is_file()) {
        return Ok(std::fs::canonicalize(a)?);
    }
    Ok(std::fs::canonicalize(std::env::current_exe()?)?)
}

/// Install the rules through polkit (`pkexec <openmkey> --udev-helper install`).
pub fn install(opts: UdevOptions) -> Result<()> {
    run_helper(if opts.uinput {
        &["install", "--uinput"]
    } else {
        &["install"]
    })
}

/// Remove the rules file through polkit.
pub fn uninstall() -> Result<()> {
    run_helper(&["uninstall"])
}

fn run_helper(args: &[&str]) -> Result<()> {
    let pkexec = first_existing(&PKEXEC).ok_or_else(|| {
        anyhow!(tr!(
            "pkexec (polkit) est introuvable : installez les règles à la main (voir SECURITE.md)",
            "pkexec (polkit) not found: install the rules by hand (see SECURITE.md)"
        ))
    })?;
    let exe = helper_executable()?;
    let status = std::process::Command::new(pkexec)
        .arg(&exe)
        .arg("--udev-helper")
        .args(args)
        .status()
        .context("pkexec")?;
    match status.code() {
        Some(0) => Ok(()),
        Some(126) | Some(127) => bail!(tr!("autorisation refusée", "authorisation refused")),
        _ => bail!(tr!(
            "installation échouée ({})",
            "installation failed ({})",
            status
        )),
    }
}

fn udevadm(args: &[&str]) -> Result<()> {
    let bin = first_existing(&UDEVADM).ok_or_else(|| anyhow!("udevadm not found"))?;
    let st = std::process::Command::new(bin)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .status()?;
    if !st.success() {
        bail!("udevadm {}: {st}", args.join(" "));
    }
    Ok(())
}

/// Parse the helper's arguments. Only `install`, `install --uinput` and `uninstall` exist.
pub fn parse_helper_args(args: &[String]) -> Result<Option<UdevOptions>> {
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["install"] => Ok(Some(UdevOptions { uinput: false })),
        ["install", "--uinput"] => Ok(Some(UdevOptions { uinput: true })),
        ["uninstall"] => Ok(None),
        other => bail!("unexpected helper arguments: {other:?}"),
    }
}

/// Entry point of `openmkey --udev-helper …`, run as root by pkexec. Returns the exit code.
pub fn helper_main(args: &[String]) -> i32 {
    match helper(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("openmkey udev helper: {e:#}");
            1
        }
    }
}

fn helper(args: &[String]) -> Result<()> {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        bail!("must be started through pkexec");
    }
    let opts = parse_helper_args(args)?;
    match opts {
        None => match std::fs::remove_file(RULES_PATH) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        },
        Some(opts) => {
            let rules = generate(opts);
            validate(&rules)?;
            let dir = Path::new(RULES_PATH).parent().unwrap();
            if !dir.is_dir() {
                bail!("{} does not exist", dir.display());
            }
            let _ = std::fs::remove_file(RULES_TMP);
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o644)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(RULES_TMP)?;
                f.write_all(rules.as_bytes())?;
                f.sync_all()?;
            }
            // Re-read what was written and check it again before activating it.
            validate(&std::fs::read_to_string(RULES_TMP)?)?;
            std::fs::rename(RULES_TMP, RULES_PATH)?;
        }
    }
    udevadm(&["control", "--reload-rules"])?;
    udevadm(&["trigger", "--action=change", "--subsystem-match=hidraw"])?;
    if opts.is_some_and(|o| o.uinput) {
        let _ = udevadm(&["trigger", "--action=change", "--sysname-match=uinput"]);
    }
    Ok(())
}

pub fn which(bin: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    for dir in path
        .split(':')
        .chain(["/usr/bin", "/bin", "/usr/sbin", "/sbin"])
    {
        let p = Path::new(dir).join(bin);
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    None
}

/// Count hidraw nodes the current user cannot open (hint to install the rules).
pub fn inaccessible_hidraw() -> usize {
    let Ok(rd) = std::fs::read_dir("/dev") else {
        return 0;
    };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("hidraw"))
        .filter(|e| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(e.path())
                .is_err()
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_rules_are_valid_and_never_world_writable() {
        for uinput in [false, true] {
            let r = generate(UdevOptions { uinput });
            validate(&r).unwrap();
            assert!(!r.contains("MODE"), "no MODE in rules");
            assert!(!r.contains("0666"));
            assert!(r
                .lines()
                .filter(|l| l.starts_with("KERNEL"))
                .all(|l| l.contains("TAG+=\"uaccess\"")));
            assert_eq!(r.contains("KERNEL==\"uinput\""), uinput);
        }
    }

    #[test]
    fn validation_rejects_dangerous_lines() {
        let ok = generate(UdevOptions::default());
        for bad in [
            "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"373b\", TAG+=\"uaccess\", MODE=\"0666\"",
            "KERNEL==\"hidraw*\", MODE=\"0666\"",
            "KERNEL==\"hidraw*\", RUN+=\"/bin/sh -c 'id'\"",
            "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"37G1\", TAG+=\"uaccess\"",
            "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"373b\", GROUP=\"users\"",
            "#no-space comment",
            "IMPORT{program}=\"x\"",
        ] {
            let r = format!("{ok}{bad}\n");
            assert!(validate(&r).is_err(), "{bad} accepted");
        }
    }

    #[test]
    fn helper_arguments_are_strict() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_helper_args(&a(&["install"])).unwrap(),
            Some(UdevOptions { uinput: false })
        );
        assert_eq!(
            parse_helper_args(&a(&["install", "--uinput"])).unwrap(),
            Some(UdevOptions { uinput: true })
        );
        assert_eq!(parse_helper_args(&a(&["uninstall"])).unwrap(), None);
        assert!(parse_helper_args(&a(&["install", "/tmp/x.rules"])).is_err());
        assert!(parse_helper_args(&a(&[])).is_err());
    }
}

//! Programs that configure the same settings as OpenMKey.
//!
//! Only tools that write DPI, polling rate, buttons or onboard profiles are reported. Lighting
//! programs (TuxRGB, OpenRGB) are expected to run alongside OpenMKey and are never reported.
//! Warnings are informative: they never block anything.

use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// Display name of the program.
    pub name: &'static str,
    /// Matching process name, for the log.
    pub process: String,
}

/// (process name or `.exe` fragment, display name). Matching is case-insensitive.
const KNOWN: &[(&str, &str)] = &[
    ("piper", "Piper"),
    ("solaar", "Solaar"),
    ("polychromatic-controller", "Polychromatic"),
    ("polychromatic-tray-applet", "Polychromatic"),
    ("polychromatic-cli", "Polychromatic"),
    ("lghub", "Logitech G HUB (Wine)"),
    ("lghub_agent", "Logitech G HUB (Wine)"),
    ("razer synapse", "Razer Synapse (Wine)"),
    ("razercentralservice", "Razer Synapse (Wine)"),
    ("synapse3", "Razer Synapse (Wine)"),
    ("icue", "Corsair iCUE (Wine)"),
    ("steelseriesgg", "SteelSeries GG (Wine)"),
    ("atk hub", "ATK Hub (Wine)"),
    ("vxe hub", "VXE Hub (Wine)"),
];

/// Daemons OpenMKey also uses as bridges: only a conflict when OpenMKey drives a device of
/// theirs natively at the same time.
pub const BRIDGE_DAEMONS: &[(&str, &str)] = &[
    ("ratbagd", "ratbagd (libratbag)"),
    ("openrazer-daemon", "OpenRazer"),
];

/// Lighting tools that must never trigger a warning.
const LIGHTING_TOOLS: &[&str] = &["openrgb", "tuxrgb"];

fn names_of(proc_entry: &Path) -> Option<(String, String)> {
    let comm = std::fs::read_to_string(proc_entry.join("comm"))
        .ok()?
        .trim()
        .to_lowercase();
    let cmd = std::fs::read(proc_entry.join("cmdline"))
        .map(|b| {
            String::from_utf8_lossy(&b)
                .replace('\0', " ")
                .to_lowercase()
        })
        .unwrap_or_default();
    Some((comm, cmd))
}

fn matches(comm: &str, cmd: &str, pat: &str) -> bool {
    if pat.contains(' ') || cmd.contains(".exe") {
        // Wine programs show up as "xxx.exe" in the command line.
        let exe = cmd.split(".exe").next().unwrap_or("");
        let base = exe.rsplit(['/', '\\']).next().unwrap_or("");
        if !cmd.contains(".exe") {
            return false;
        }
        return base.starts_with(pat) || base.replace(['_', '-'], " ").starts_with(pat);
    }
    comm == pat
        || cmd.split_whitespace().next().and_then(|a| a.rsplit('/').next()).is_some_and(|b| b == pat)
        // python programs: "python3 /usr/bin/solaar"
        || cmd.split_whitespace().nth(1).and_then(|a| a.rsplit('/').next()).is_some_and(|b| b == pat)
}

/// Scan `/proc` (or another directory with the same layout, for tests).
pub fn scan(proc_dir: &Path, bridges: &[&str]) -> Vec<Conflict> {
    let mut out: Vec<Conflict> = Vec::new();
    let Ok(rd) = std::fs::read_dir(proc_dir) else {
        return out;
    };
    for e in rd.flatten() {
        if !e
            .file_name()
            .to_string_lossy()
            .bytes()
            .all(|b| b.is_ascii_digit())
        {
            continue;
        }
        let Some((comm, cmd)) = names_of(&e.path()) else {
            continue;
        };
        if LIGHTING_TOOLS.iter().any(|l| comm.starts_with(l)) {
            continue;
        }
        let bridge = BRIDGE_DAEMONS.iter().filter(|(p, _)| bridges.contains(p));
        for (pat, name) in KNOWN.iter().chain(bridge) {
            if matches(&comm, &cmd, pat) && !out.iter().any(|c| c.name == *name) {
                out.push(Conflict {
                    name,
                    process: comm.clone(),
                });
            }
        }
    }
    out.sort_by_key(|c| c.name);
    out
}

pub fn detect(bridges: &[&str]) -> Vec<Conflict> {
    scan(Path::new("/proc"), bridges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_proc(procs: &[(&str, &str)]) -> tempdir::Dir {
        let d = tempdir::Dir::new();
        for (i, (comm, cmd)) in procs.iter().enumerate() {
            let p = d.0.join(format!("{}", 100 + i));
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(p.join("cmdline"), cmd.replace(' ', "\0")).unwrap();
        }
        std::fs::create_dir_all(d.0.join("self")).unwrap();
        d
    }

    mod tempdir {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new() -> Self {
                use std::sync::atomic::{AtomicUsize, Ordering};
                static N: AtomicUsize = AtomicUsize::new(0);
                let p = std::env::temp_dir().join(format!(
                    "openmkey-conflicts-{}-{}",
                    std::process::id(),
                    N.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir_all(&p).unwrap();
                Self(p)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn lighting_tools_are_never_reported() {
        let d = fake_proc(&[
            ("openrgb", "/usr/bin/openrgb --server"),
            ("tuxrgb", "/home/u/Apps/TuxRGB.AppImage"),
            ("bash", "/bin/bash"),
        ]);
        assert!(scan(&d.0, &["ratbagd", "openrazer-daemon"]).is_empty());
    }

    #[test]
    fn reports_configuration_tools() {
        let d = fake_proc(&[
            ("piper", "/usr/bin/python3 /usr/bin/piper"),
            ("solaar", "/usr/bin/python3 /usr/bin/solaar --window=hide"),
            ("ratbagd", "/usr/libexec/ratbagd"),
            (
                "lghub.exe",
                "C:\\Program Files\\LGHUB\\lghub.exe --background",
            ),
            ("openrgb", "openrgb"),
        ]);
        let names: Vec<_> = scan(&d.0, &[]).into_iter().map(|c| c.name).collect();
        assert_eq!(names, vec!["Logitech G HUB (Wine)", "Piper", "Solaar"]);
        // ratbagd only counts when OpenMKey drives one of its devices natively.
        let names: Vec<_> = scan(&d.0, &["ratbagd"])
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert!(names.contains(&"ratbagd (libratbag)"));
    }
}

//! Desktop integration: autostart, menu entry, distribution detection, single instance.

use anyhow::Result;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "io.github.openmkey.OpenMKey";
const ICON_SVG: &[u8] = include_bytes!("../../../assets/openmkey.svg");

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback)
    })
}

/// Path used to relaunch OpenMKey (the AppImage file, not its mount point).
pub fn exe_path() -> PathBuf {
    crate::update::appimage_path()
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("openmkey"))
}

fn quote(p: &std::path::Path) -> String {
    format!(
        "\"{}\"",
        p.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$")
    )
}

/// Marker written in the entries OpenMKey creates itself, so it never touches anyone else's.
const MARKER: &str = "X-OpenMKey-Integration=auto";

fn desktop_entry(extra_args: &str, autostart: bool) -> String {
    let exe = exe_path();
    let mut s = format!(
        "[Desktop Entry]\nType=Application\nName=OpenMKey\n\
         GenericName=Mouse and keyboard configuration\nGenericName[fr]=Configuration souris et clavier\n\
         Comment=Configure gaming mice and keyboards: DPI, polling rate, LOD, buttons, macros\n\
         Comment[fr]=Configurer souris et claviers : DPI, fréquence, LOD, boutons, macros\n\
         Exec={} {extra_args}\nTryExec={}\nIcon={APP_ID}\nTerminal=false\nCategories=Settings;HardwareSettings;\n\
         Keywords=mouse;keyboard;dpi;polling;macro;souris;clavier;\nStartupNotify=true\nStartupWMClass={APP_ID}\n{MARKER}\n",
        quote(&exe),
        exe.display()
    );
    if autostart {
        s.push_str("X-GNOME-Autostart-enabled=true\nX-KDE-autostart-after=panel\nNoDisplay=true\n");
    }
    s
}

pub fn autostart_file() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
        .join("autostart")
        .join(format!("{APP_ID}.desktop"))
}

pub fn autostart_enabled() -> bool {
    autostart_file().is_file()
}

/// One autostart file only: ours, at a fixed name. Older or duplicated copies that OpenMKey
/// created (marker or launching the same executable) are removed.
pub fn set_autostart(on: bool) -> Result<()> {
    let f = autostart_file();
    let dir = f.parent().unwrap().to_path_buf();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let me = std::fs::canonicalize(exe_path()).ok();
        for e in rd.flatten() {
            let p = e.path();
            if p == f || p.extension().is_none_or(|x| x != "desktop") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let ours = text.lines().any(|l| l.trim() == MARKER);
            let same_exe = me.is_some()
                && entry_targets(&text)
                    .iter()
                    .any(|t| std::fs::canonicalize(t).ok() == me);
            if ours
                || (same_exe
                    && e.file_name()
                        .to_string_lossy()
                        .to_lowercase()
                        .contains("openmkey"))
            {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    if on {
        std::fs::create_dir_all(&dir)?;
        write_atomic(&f, &desktop_entry("--background", true))?;
    } else if f.exists() {
        std::fs::remove_file(&f)?;
    }
    Ok(())
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("desktop.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn applications_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("applications")
}

fn menu_file() -> PathBuf {
    applications_dir().join(format!("{APP_ID}.desktop"))
}

pub fn menu_integrated() -> bool {
    menu_file().is_file()
}

/// Split an Exec= value the way the Desktop Entry spec does (double quotes, backslash escapes).
fn exec_tokens(v: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut esc, mut any) =
        (Vec::new(), String::new(), false, false, false);
    for ch in v.chars() {
        if esc {
            cur.push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == '"' {
            quoted = !quoted;
            any = true;
        } else if ch.is_whitespace() && !quoted {
            if any || !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            any = false;
        } else {
            cur.push(ch);
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Executables an entry launches: TryExec, and the program of Exec (skipping `env VAR=…`).
fn entry_targets(text: &str) -> Vec<PathBuf> {
    let mut in_entry = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("TryExec=") {
            out.push(PathBuf::from(v.trim()));
        } else if let Some(v) = line.strip_prefix("Exec=") {
            let toks = exec_tokens(v);
            let prog = toks
                .iter()
                .skip_while(|t| *t == "env" || (t.contains('=') && !t.starts_with('/')))
                .find(|t| !t.starts_with('-'));
            if let Some(p) = prog {
                out.push(PathBuf::from(p));
            }
        }
    }
    out
}

/// An entry created by another AppImage manager (Gear Lever, AppImageLauncher…) that launches
/// the same AppImage. Returns (entry file, manager name).
pub fn external_entry(apps_dir: &Path, target: &Path) -> Option<(PathBuf, String)> {
    let target = std::fs::canonicalize(target).ok()?;
    let rd = std::fs::read_dir(apps_dir).ok()?;
    let mut found = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "desktop") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        if text.lines().any(|l| l.trim() == MARKER) {
            continue; // ours
        }
        if entry_targets(&text)
            .iter()
            .any(|t| std::fs::canonicalize(t).ok().as_ref() == Some(&target))
        {
            let file = e.file_name().to_string_lossy().to_string();
            let manager = if file.starts_with("gearlever_") {
                "Gear Lever".to_string()
            } else if file.starts_with("appimagekit_") {
                "AppImageLauncher".to_string()
            } else {
                file.trim_end_matches(".desktop").to_string()
            };
            found.push((p, manager));
        }
    }
    found.sort();
    found.into_iter().next()
}

/// Who already integrates this AppImage in the menu, if not OpenMKey itself.
pub fn menu_manager() -> Option<String> {
    let me = crate::update::appimage_path()?;
    external_entry(&applications_dir(), &me).map(|(_, m)| m)
}

#[derive(Debug, PartialEq, Eq)]
pub enum MenuResult {
    Added,
    /// Another manager already provides an entry: nothing was created (ours was removed).
    ManagedBy(String),
}

/// Add OpenMKey to the application menu (desktop entry + icon), unless another AppImage
/// manager already did: KDE search would then show it twice.
pub fn integrate_menu() -> Result<MenuResult> {
    if let Some(m) = menu_manager() {
        remove_menu()?;
        return Ok(MenuResult::ManagedBy(m));
    }
    let data = xdg("XDG_DATA_HOME", ".local/share");
    let icon = data.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"));
    std::fs::create_dir_all(icon.parent().unwrap())?;
    std::fs::write(&icon, ICON_SVG)?;
    // Icon name of version 1.1.
    let old = data.join("icons/hicolor/scalable/apps/openmkey.svg");
    if std::fs::read(&old).map(|b| b == ICON_SVG).unwrap_or(false) {
        let _ = std::fs::remove_file(old);
    }
    let f = menu_file();
    std::fs::create_dir_all(f.parent().unwrap())?;
    write_atomic(&f, &desktop_entry("%U", false))?;
    let _ = std::process::Command::new("update-desktop-database")
        .arg(f.parent().unwrap())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    Ok(MenuResult::Added)
}

/// Remove the menu entry OpenMKey created (never one written by somebody else).
pub fn remove_menu() -> Result<()> {
    let f = menu_file();
    if let Ok(text) = std::fs::read_to_string(&f) {
        // Entries written by 1.1 had no marker yet; they are recognised by their comment.
        let ours = text.lines().any(|l| l.trim() == MARKER)
            || text.contains(
                "Comment=Configurer souris et claviers : DPI, fréquence, LOD, macros, RGB",
            );
        if ours {
            std::fs::remove_file(&f)?;
        }
    }
    Ok(())
}

/// Keep menu/autostart entries pointing at the current AppImage after a move or an update,
/// and drop our menu entry when Gear Lever / AppImageLauncher integrate the AppImage.
pub fn refresh_entries() {
    if autostart_enabled() {
        let _ = set_autostart(true);
    }
    if menu_integrated() {
        let _ = integrate_menu();
    }
}

pub fn open_url(url: &str) {
    for bin in ["xdg-open", "gio", "kde-open", "gnome-open"] {
        let mut c = std::process::Command::new(bin);
        if bin == "gio" {
            c.arg("open");
        }
        if c.arg(url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}

// ------------------------------------------------------------------ distribution

#[derive(Clone, Debug, Default)]
pub struct Distro {
    pub name: String,
    pub family: Family,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Family {
    Debian,
    Ubuntu,
    Fedora,
    Arch,
    Suse,
    Void,
    Alpine,
    Gentoo,
    #[default]
    Other,
}

pub fn distro() -> Distro {
    let txt = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let get = |k: &str| {
        txt.lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .map(|v| v.trim_matches('"').to_lowercase())
            .unwrap_or_default()
    };
    let name = txt
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim_matches('"').to_string())
        .unwrap_or_else(|| "Linux".into());
    let ids = format!("{} {}", get("ID"), get("ID_LIKE"));
    let has = |w: &str| ids.split_whitespace().any(|x| x == w);
    let family =
        if has("ubuntu") || has("pop") || has("linuxmint") || has("elementary") || has("zorin") {
            Family::Ubuntu
        } else if has("debian") {
            Family::Debian
        } else if has("fedora") || has("rhel") || has("centos") || has("nobara") {
            Family::Fedora
        } else if has("arch") || has("manjaro") || has("endeavouros") || has("cachyos") {
            Family::Arch
        } else if has("suse") || has("opensuse") || ids.contains("opensuse") {
            Family::Suse
        } else if has("void") {
            Family::Void
        } else if has("alpine") {
            Family::Alpine
        } else if has("gentoo") {
            Family::Gentoo
        } else {
            Family::Other
        };
    Distro { name, family }
}

/// Suggested command to install ratbagd (libratbag).
pub fn ratbag_command(d: &Distro) -> String {
    match d.family {
        Family::Debian | Family::Ubuntu => "sudo apt install ratbagd",
        Family::Fedora => "sudo dnf install libratbag-ratbagd",
        Family::Arch => "sudo pacman -S libratbag",
        Family::Suse => "sudo zypper install libratbag-tools",
        Family::Void => "sudo xbps-install -S libratbag",
        Family::Alpine => "sudo apk add libratbag",
        Family::Gentoo => "sudo emerge dev-libs/libratbag",
        Family::Other => openmkey_core::tr!(
            "Installez le paquet « libratbag » (service ratbagd) de votre distribution",
            "Install your distribution's “libratbag” package (ratbagd service)"
        ),
    }
    .to_string()
}

/// Suggested command to install the OpenRazer daemon.
pub fn openrazer_command(d: &Distro) -> String {
    match d.family {
        Family::Ubuntu => {
            "sudo add-apt-repository ppa:openrazer/stable && sudo apt install openrazer-meta"
        }
        Family::Debian => "sudo apt install openrazer-meta",
        Family::Fedora => {
            "sudo dnf install openrazer-meta  # hardware:razer repository, see openrazer.github.io"
        }
        Family::Arch => "sudo pacman -S openrazer-daemon openrazer-driver-dkms",
        Family::Suse => "sudo zypper install openrazer-meta",
        Family::Gentoo => "sudo emerge sys-apps/openrazer",
        _ => openmkey_core::tr!(
            "Voir https://openrazer.github.io pour votre distribution",
            "See https://openrazer.github.io for your distribution"
        ),
    }
    .to_string()
}

// ------------------------------------------------------------------ single instance

/// Activation token handed over by a second launch (Wayland xdg-activation / X11 startup id),
/// used to raise the existing window.
pub static ACTIVATION_TOKEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Try to become the only running instance (lock = abstract Unix socket `openmkey-<uid>`).
/// If another one is running, ask it to show its window and return `None`.
pub fn single_instance(on_show: fn()) -> Option<()> {
    // SAFETY: getuid has no preconditions.
    let name = format!("openmkey-{}", unsafe { libc::getuid() });
    single_instance_named(&name, on_show)
}

pub fn single_instance_named(name: &str, on_show: fn()) -> Option<()> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
    let addr = SocketAddr::from_abstract_name(name.as_bytes()).ok()?;
    match UnixListener::bind_addr(&addr) {
        Ok(listener) => {
            std::thread::Builder::new()
                .name("openmkey-instance".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let mut line = String::new();
                        let _ = BufReader::new(&stream).take(512).read_line(&mut line);
                        let mut parts = line.split_whitespace();
                        if parts.next() == Some("show") {
                            let token = parts.next().filter(|t| t.len() < 256).map(str::to_string);
                            if let Ok(mut t) = ACTIVATION_TOKEN.lock() {
                                *t = token;
                            }
                            on_show();
                        }
                    }
                })
                .ok()?;
            Some(())
        }
        Err(_) => {
            if let Ok(mut s) = UnixStream::connect_addr(&addr) {
                let token = std::env::var("XDG_ACTIVATION_TOKEN")
                    .or_else(|_| std::env::var("DESKTOP_STARTUP_ID"))
                    .unwrap_or_default();
                let token: String = token.chars().filter(|c| !c.is_whitespace()).collect();
                let _ = s.write_all(format!("show {token}\n").as_bytes());
                return None;
            }
            Some(()) // socket unusable: run anyway
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openmkey-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    static SHOWN: AtomicUsize = AtomicUsize::new(0);
    fn shown() {
        SHOWN.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn second_instance_wakes_the_first() {
        let name = format!("openmkey-test-{}", std::process::id());
        assert_eq!(
            single_instance_named(&name, shown),
            Some(()),
            "first launch owns the lock"
        );
        assert_eq!(
            single_instance_named(&name, shown),
            None,
            "second launch must exit"
        );
        assert_eq!(
            single_instance_named(&name, shown),
            None,
            "and so must a third"
        );
        for _ in 0..100 {
            if SHOWN.load(Ordering::SeqCst) >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            SHOWN.load(Ordering::SeqCst),
            2,
            "each extra launch raises the existing window"
        );
    }

    #[test]
    fn detects_gear_lever_entry() {
        let d = tmp("gearlever");
        let apps = d.join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        let real = d.join("AppImages").join("openmkey.appimage");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, b"ELF").unwrap();
        // The user launches OpenMKey through a symlink: paths must match after resolution.
        let link = d.join("OpenMKey-latest.AppImage");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        std::fs::write(
            apps.join("gearlever_openmkey_a1b2c3.desktop"),
            format!("[Desktop Entry]\nName=OpenMKey\nExec=\"{}\" %U\nIcon=gearlever_openmkey\nType=Application\nX-AppImage-Version=1.2.0\n", real.display()),
        )
        .unwrap();
        std::fs::write(
            apps.join("org.kde.kate.desktop"),
            "[Desktop Entry]\nExec=kate %U\n",
        )
        .unwrap();
        let (file, manager) = external_entry(&apps, &link).expect("Gear Lever entry found");
        assert_eq!(manager, "Gear Lever");
        assert!(file.ends_with("gearlever_openmkey_a1b2c3.desktop"));
        // Another AppImage is not a match.
        let other = d.join("Other.AppImage");
        std::fs::write(&other, b"ELF").unwrap();
        assert!(external_entry(&apps, &other).is_none());
    }

    #[test]
    fn detects_appimagelauncher_and_ignores_own_entry() {
        let d = tmp("ail");
        let apps = d.join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        let img = d.join("Applications").join("OpenMKey_c0ffee.AppImage");
        std::fs::create_dir_all(img.parent().unwrap()).unwrap();
        std::fs::write(&img, b"ELF").unwrap();
        // Our own entry (marker) never counts as an external one.
        std::fs::write(
            apps.join(format!("{APP_ID}.desktop")),
            format!("[Desktop Entry]\nExec=\"{}\" %U\n{MARKER}\n", img.display()),
        )
        .unwrap();
        assert!(external_entry(&apps, &img).is_none());
        std::fs::write(
            apps.join("appimagekit_0123456789abcdef-OpenMKey.desktop"),
            format!(
                "[Desktop Entry]\nExec=env APPIMAGELAUNCHER_DISABLE=1 {} %U\nTryExec={}\n",
                img.display(),
                img.display()
            ),
        )
        .unwrap();
        assert_eq!(
            external_entry(&apps, &img).map(|x| x.1),
            Some("AppImageLauncher".to_string())
        );
    }

    #[test]
    fn exec_parsing() {
        assert_eq!(
            exec_tokens(r#""/home/a b/x.AppImage" --background"#),
            vec!["/home/a b/x.AppImage", "--background"]
        );
        assert_eq!(exec_tokens(r#"/opt/x\ y %U"#), vec!["/opt/x y", "%U"]);
        let t = entry_targets(
            "[Desktop Entry]\nExec=env FOO=1 \"/a/b c\" %U\n[Desktop Action x]\nExec=/other\n",
        );
        assert_eq!(t, vec![PathBuf::from("/a/b c")]);
    }

    #[test]
    fn desktop_entry_is_consistent() {
        let e = desktop_entry("%U", false);
        assert!(e.contains(&format!("StartupWMClass={APP_ID}\n")));
        assert!(e.contains(&format!("Icon={APP_ID}\n")));
        assert!(e.contains(MARKER));
        assert!(!e.contains("SingleMainWindow"));
    }
}

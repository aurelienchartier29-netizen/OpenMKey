//! Detection of the focused application (X11, Hyprland, Sway) and of running processes
//! (works on every compositor, including GNOME/KDE Wayland).

use std::collections::HashSet;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Hyprland,
    Sway,
    X11,
    ProcessesOnly,
}

pub fn backend() -> Backend {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        Backend::Hyprland
    } else if std::env::var_os("SWAYSOCK").is_some() {
        Backend::Sway
    } else if std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none()
    {
        Backend::X11
    } else {
        Backend::ProcessesOnly
    }
}

pub fn backend_label() -> &'static str {
    match backend() {
        Backend::Hyprland => crate::tr!("Hyprland (fenêtre active)", "Hyprland (active window)"),
        Backend::Sway => crate::tr!("Sway / i3 (fenêtre active)", "Sway / i3 (active window)"),
        Backend::X11 => crate::tr!("X11 (fenêtre active)", "X11 (active window)"),
        Backend::ProcessesOnly => crate::tr!(
            "Processus en cours (Wayland)",
            "Running processes (Wayland)"
        ),
    }
}

/// Lower-cased window class / app-id of the focused window, when the session allows it.
pub fn focused_app() -> Option<String> {
    match backend() {
        Backend::Hyprland => hyprland(),
        Backend::Sway => sway(),
        Backend::X11 => x11(),
        Backend::ProcessesOnly => None,
    }
    .map(|s| s.to_lowercase())
}

fn hyprland() -> Option<String> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let rt = std::env::var("XDG_RUNTIME_DIR")
        .unwrap_or_else(|_| format!("/run/user/{}", unsafe { libc::getuid() }));
    let candidates = [
        format!("{rt}/hypr/{sig}/.socket.sock"),
        format!("/tmp/hypr/{sig}/.socket.sock"),
    ];
    for p in candidates {
        if let Ok(mut s) = UnixStream::connect(&p) {
            s.set_read_timeout(Some(Duration::from_millis(300))).ok();
            s.write_all(b"j/activewindow").ok()?;
            let mut out = String::new();
            s.read_to_string(&mut out).ok();
            let v: serde_json::Value = serde_json::from_str(&out).ok()?;
            return v.get("class").and_then(|c| c.as_str()).map(String::from);
        }
    }
    None
}

fn sway() -> Option<String> {
    let path = std::env::var("SWAYSOCK").ok()?;
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(500))).ok();
    let mut msg = b"i3-ipc".to_vec();
    msg.extend(0u32.to_ne_bytes());
    msg.extend(4u32.to_ne_bytes()); // GET_TREE
    s.write_all(&msg).ok()?;
    let mut hdr = [0u8; 14];
    s.read_exact(&mut hdr).ok()?;
    let len = u32::from_ne_bytes(hdr[6..10].try_into().ok()?) as usize;
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    fn find(v: &serde_json::Value) -> Option<String> {
        if v.get("focused").and_then(|f| f.as_bool()) == Some(true) {
            if let Some(a) = v.get("app_id").and_then(|a| a.as_str()) {
                return Some(a.to_string());
            }
            if let Some(c) = v
                .pointer("/window_properties/class")
                .and_then(|c| c.as_str())
            {
                return Some(c.to_string());
            }
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(arr) = v.get(key).and_then(|n| n.as_array()) {
                for n in arr {
                    if let Some(r) = find(n) {
                        return Some(r);
                    }
                }
            }
        }
        None
    }
    find(&v)
}

#[cfg(feature = "x11")]
fn x11() -> Option<String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let active = conn
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let reply = conn
        .get_property(false, root, active, AtomEnum::WINDOW, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let win = reply.value32()?.next()?;
    if win == 0 {
        return None;
    }
    let cls = conn
        .get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
        .ok()?
        .reply()
        .ok()?;
    // WM_CLASS = "instance\0class\0"
    let parts: Vec<&[u8]> = cls
        .value
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .collect();
    parts
        .last()
        .map(|p| String::from_utf8_lossy(p).into_owned())
}

#[cfg(not(feature = "x11"))]
fn x11() -> Option<String> {
    None
}

/// Lower-cased names of running processes (comm + executable basename, incl. Wine `.exe`).
pub fn running_processes() -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return out;
    };
    let uid = unsafe { libc::getuid() };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(pid) = name
            .to_str()
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        use std::os::unix::fs::MetadataExt;
        if e.metadata().map(|m| m.uid() != uid).unwrap_or(true) {
            continue;
        }
        if let Ok(c) = std::fs::read_to_string(format!("/proc/{pid}/comm")) {
            out.insert(c.trim().to_lowercase());
        }
        if let Ok(cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) {
            if let Some(arg0) = cmd.split(|b| *b == 0).next() {
                let s = String::from_utf8_lossy(arg0);
                let base = s.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
                if !base.is_empty() {
                    out.insert(base.clone());
                    if let Some(stem) = base.strip_suffix(".exe") {
                        out.insert(stem.to_string());
                    }
                }
            }
        }
    }
    out
}

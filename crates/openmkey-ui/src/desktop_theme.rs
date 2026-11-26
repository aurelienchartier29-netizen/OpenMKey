//! Desktop (KDE Plasma) colour scheme: light / dark and accent colour.
//!
//! Read from the XDG desktop portal (`org.freedesktop.portal.Settings`, keys `color-scheme` and
//! `accent-color` of `org.freedesktop.appearance`) and followed live through its
//! `SettingChanged` signal. Without a portal, `~/.config/kdeglobals` is read and watched with
//! inotify (KDE rewrites it whenever the theme changes).

use std::path::{Path, PathBuf};
use zbus::zvariant::{OwnedValue, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DesktopTheme {
    pub dark: Option<bool>,
    pub accent: Option<(u8, u8, u8)>,
}

impl DesktopTheme {
    fn or(self, other: DesktopTheme) -> DesktopTheme {
        DesktopTheme {
            dark: self.dark.or(other.dark),
            accent: self.accent.or(other.accent),
        }
    }
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const NS: &str = "org.freedesktop.appearance";

fn unwrap_variant(v: Value<'_>) -> Value<'_> {
    let mut v = v;
    while let Value::Value(inner) = v {
        v = *inner;
    }
    v
}

fn parse_scheme(v: &Value<'_>) -> Option<bool> {
    match unwrap_variant(v.try_clone().ok()?) {
        Value::U32(1) => Some(true),
        Value::U32(2) => Some(false),
        _ => None, // 0 = no preference
    }
}

fn parse_accent(v: &Value<'_>) -> Option<(u8, u8, u8)> {
    let Value::Structure(s) = unwrap_variant(v.try_clone().ok()?) else {
        return None;
    };
    let f: Vec<f64> = s
        .fields()
        .iter()
        .filter_map(|x| f64::try_from(x).ok())
        .collect();
    if f.len() != 3 || f.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return None; // out of range = "no accent set"
    }
    let q = |c: f64| (c * 255.0).round() as u8;
    Some((q(f[0]), q(f[1]), q(f[2])))
}

fn portal_read(proxy: &zbus::blocking::Proxy<'_>, key: &str) -> Option<OwnedValue> {
    if let Ok(m) = proxy.call_method("ReadOne", &(NS, key)) {
        return m.body().deserialize::<OwnedValue>().ok();
    }
    // Older portals only have the deprecated Read (value wrapped in one more variant).
    proxy
        .call_method("Read", &(NS, key))
        .ok()?
        .body()
        .deserialize::<OwnedValue>()
        .ok()
}

fn portal() -> Option<(zbus::blocking::Connection, DesktopTheme)> {
    let conn = zbus::blocking::Connection::session().ok()?;
    let proxy = zbus::blocking::Proxy::new(&conn, PORTAL, PORTAL_PATH, SETTINGS).ok()?;
    let dark = portal_read(&proxy, "color-scheme").and_then(|v| parse_scheme(&v));
    let accent = portal_read(&proxy, "accent-color").and_then(|v| parse_accent(&v));
    drop(proxy);
    Some((conn, DesktopTheme { dark, accent }))
}

pub fn kdeglobals_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("kdeglobals")
}

fn rgb_triplet(v: &str) -> Option<(u8, u8, u8)> {
    let p: Vec<u8> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (p.len() >= 3).then(|| (p[0], p[1], p[2]))
}

/// Parse kdeglobals: `[General] AccentColor=r,g,b` and the window background luminance.
pub fn parse_kdeglobals(text: &str) -> DesktopTheme {
    let mut section = String::new();
    let mut t = DesktopTheme::default();
    let mut window_bg = None;
    let mut view_bg = None;
    let mut scheme_name = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s.to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match (section.as_str(), k.trim()) {
            ("General", "AccentColor") => t.accent = rgb_triplet(v),
            ("General", "ColorScheme") => scheme_name = v.trim().to_lowercase(),
            ("Colors:Window", "BackgroundNormal") => window_bg = rgb_triplet(v),
            ("Colors:View", "BackgroundNormal") => view_bg = rgb_triplet(v),
            _ => {}
        }
    }
    if let Some((r, g, b)) = window_bg.or(view_bg) {
        let lum = 0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64;
        t.dark = Some(lum < 128.0);
    } else if !scheme_name.is_empty() {
        t.dark = Some(scheme_name.contains("dark"));
    }
    t
}

pub fn read_kdeglobals(path: &Path) -> DesktopTheme {
    std::fs::read_to_string(path)
        .map(|s| parse_kdeglobals(&s))
        .unwrap_or_default()
}

/// Current desktop theme: portal first, kdeglobals for what the portal does not say.
/// Blocking (D-Bus): only called from background threads.
fn read_now() -> DesktopTheme {
    let k = read_kdeglobals(&kdeglobals_path());
    match portal() {
        Some((_, p)) => p.or(k),
        None => k,
    }
}

static CACHE: std::sync::Mutex<Option<DesktopTheme>> = std::sync::Mutex::new(None);

fn refresh_cache() -> DesktopTheme {
    let t = read_now();
    if let Ok(mut c) = CACHE.lock() {
        *c = Some(t);
    }
    t
}

/// Last known desktop theme, without blocking the interface: until the portal has answered
/// (background thread), kdeglobals alone is used.
pub fn cached() -> DesktopTheme {
    if let Some(t) = CACHE.lock().ok().and_then(|c| *c) {
        return t;
    }
    read_kdeglobals(&kdeglobals_path())
}

/// Call `on_change` (from a background thread) whenever the desktop theme changes, and once
/// as soon as the portal has been read.
pub fn watch(on_change: impl Fn() + Send + Clone + 'static) {
    let cb = on_change.clone();
    let _ = std::thread::Builder::new()
        .name("theme-portal".into())
        .spawn(move || {
            let first = refresh_cache();
            if first != read_kdeglobals(&kdeglobals_path()) {
                cb();
            }
            let Some((conn, _)) = portal() else { return };
            let Ok(proxy) = zbus::blocking::Proxy::new(&conn, PORTAL, PORTAL_PATH, SETTINGS) else {
                return;
            };
            let Ok(signals) = proxy.receive_signal("SettingChanged") else {
                return;
            };
            for m in signals {
                if let Ok((ns, key, _v)) = m.body().deserialize::<(String, String, OwnedValue)>() {
                    if ns == NS && (key == "color-scheme" || key == "accent-color") {
                        refresh_cache();
                        cb();
                    }
                }
            }
        });
    // kdeglobals is watched as well: some portals do not forward the accent colour.
    let _ = std::thread::Builder::new()
        .name("theme-kdeglobals".into())
        .spawn(move || {
            watch_file(move || {
                refresh_cache();
                on_change();
            })
        });
}

fn watch_file(on_change: impl Fn()) {
    let path = kdeglobals_path();
    let Some(dir) = path.parent().map(Path::to_path_buf) else {
        return;
    };
    let Ok(cdir) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else {
        return;
    };
    // SAFETY: inotify calls on an owned descriptor; the buffer outlives every read.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC);
        if fd < 0 {
            return;
        }
        if libc::inotify_add_watch(
            fd,
            cdir.as_ptr(),
            libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE,
        ) < 0
        {
            libc::close(fd);
            return;
        }
        let mut buf = [0u8; 4096];
        let mut last = read_kdeglobals(&path);
        loop {
            let n = libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len());
            if n <= 0 {
                break;
            }
            let mut off = 0usize;
            let mut hit = false;
            while off + std::mem::size_of::<libc::inotify_event>() <= n as usize {
                let ev = &*(buf.as_ptr().add(off) as *const libc::inotify_event);
                let name_start = off + std::mem::size_of::<libc::inotify_event>();
                let name = &buf[name_start..name_start + ev.len as usize];
                let name = name.split(|b| *b == 0).next().unwrap_or(&[]);
                if name == b"kdeglobals" {
                    hit = true;
                }
                off = name_start + ev.len as usize;
            }
            if hit {
                let now = read_kdeglobals(&path);
                if now != last {
                    last = now;
                    on_change();
                }
            }
        }
        libc::close(fd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_breeze_dark() {
        let t = parse_kdeglobals(
            "[General]\nColorScheme=BreezeDark\nAccentColor=61,174,233\n\n[Colors:Window]\nBackgroundNormal=32,35,38\n",
        );
        assert_eq!(
            t,
            DesktopTheme {
                dark: Some(true),
                accent: Some((61, 174, 233))
            }
        );
    }

    #[test]
    fn parses_breeze_light_without_accent() {
        let t = parse_kdeglobals(
            "[Colors:Window]\nBackgroundNormal=239,240,241\n[General]\nColorScheme=BreezeLight\n",
        );
        assert_eq!(
            t,
            DesktopTheme {
                dark: Some(false),
                accent: None
            }
        );
        assert_eq!(
            parse_kdeglobals("[General]\nColorScheme=MyDarkScheme\n").dark,
            Some(true)
        );
        assert_eq!(parse_kdeglobals("").dark, None);
    }

    #[test]
    fn portal_values() {
        assert_eq!(parse_scheme(&Value::U32(1)), Some(true));
        assert_eq!(parse_scheme(&Value::U32(2)), Some(false));
        assert_eq!(parse_scheme(&Value::Value(Box::new(Value::U32(0)))), None);
        let acc = Value::from((0.2f64, 0.5f64, 1.0f64));
        assert_eq!(parse_accent(&acc), Some((51, 128, 255)));
        let unset = Value::from((-1.0f64, 2.0f64, 0.0f64));
        assert_eq!(parse_accent(&unset), None);
    }
}

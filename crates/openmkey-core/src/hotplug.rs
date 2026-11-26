//! Hot-plug notifications from the kernel / udev netlink socket.
//!
//! A dedicated thread blocks in `recv()` on a `NETLINK_KOBJECT_UEVENT` socket: no periodic
//! scanning, no CPU used while nothing is plugged or unplugged. Events from udevd (group 2) are
//! preferred because they arrive after the rules ran, when the `uaccess` ACL is already in place;
//! the raw kernel group is used when udevd is not running.

use anyhow::{bail, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    Remove,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uevent {
    pub action: Action,
    pub subsystem: String,
    pub devname: Option<String>,
}

const UDEV_GROUP: u32 = 2;
const KERNEL_GROUP: u32 = 1;

/// Parse one netlink message (udevd "libudev" format or raw kernel format).
pub fn parse(buf: &[u8]) -> Option<Uevent> {
    let props: &[u8] = if buf.starts_with(b"libudev\0") {
        if buf.len() < 24 {
            return None;
        }
        let magic = u32::from_be_bytes(buf[8..12].try_into().ok()?);
        if magic != 0xfeed_cafe {
            return None;
        }
        let off = u32::from_ne_bytes(buf[16..20].try_into().ok()?) as usize;
        let len = u32::from_ne_bytes(buf[20..24].try_into().ok()?) as usize;
        buf.get(off..off.checked_add(len)?)?
    } else {
        // "add@/devices/…\0KEY=VALUE\0…": skip the header line.
        let nul = buf.iter().position(|b| *b == 0)?;
        if !buf[..nul].contains(&b'@') {
            return None;
        }
        &buf[nul + 1..]
    };
    let mut ev = Uevent {
        action: Action::Other,
        subsystem: String::new(),
        devname: None,
    };
    for kv in props.split(|b| *b == 0) {
        let Ok(kv) = std::str::from_utf8(kv) else {
            continue;
        };
        let Some((k, v)) = kv.split_once('=') else {
            continue;
        };
        match k {
            "ACTION" => {
                ev.action = match v {
                    "add" => Action::Add,
                    "remove" => Action::Remove,
                    _ => Action::Other,
                }
            }
            "SUBSYSTEM" => ev.subsystem = v.to_string(),
            "DEVNAME" => ev.devname = Some(v.to_string()),
            _ => {}
        }
    }
    Some(ev)
}

struct Socket(libc::c_int);

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the descriptor is owned by this struct.
        unsafe { libc::close(self.0) };
    }
}

fn open(group: u32) -> Result<Socket> {
    // SAFETY: plain socket/bind calls with a zero-initialised sockaddr_nl.
    unsafe {
        let fd = libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC,
            libc::NETLINK_KOBJECT_UEVENT,
        );
        if fd < 0 {
            bail!("netlink socket: {}", std::io::Error::last_os_error());
        }
        let s = Socket(fd);
        let mut addr: libc::sockaddr_nl = std::mem::zeroed();
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        addr.nl_groups = group;
        if libc::bind(
            fd,
            &addr as *const libc::sockaddr_nl as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        ) < 0
        {
            bail!("netlink bind: {}", std::io::Error::last_os_error());
        }
        Ok(s)
    }
}

/// Start the monitor thread. `on_event` is called for every add/remove of a hidraw node.
/// Returns an error when netlink is unavailable (the caller then falls back to slow polling).
pub fn spawn(on_event: impl Fn(Uevent) + Send + 'static) -> Result<()> {
    let group = if std::path::Path::new("/run/udev/control").exists() {
        UDEV_GROUP
    } else {
        KERNEL_GROUP
    };
    let sock = open(group)?;
    std::thread::Builder::new()
        .name("hotplug".into())
        .spawn(move || {
            let sock = sock; // move the owner (and its Drop) into the thread, not just the fd
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                // SAFETY: buf is valid for buf.len() bytes; blocking recv.
                let n = unsafe {
                    libc::recv(sock.0, buf.as_mut_ptr() as *mut libc::c_void, buf.len(), 0)
                };
                if n < 0 {
                    let e = std::io::Error::last_os_error();
                    if e.kind() == std::io::ErrorKind::Interrupted
                        || e.raw_os_error() == Some(libc::ENOBUFS)
                    {
                        continue;
                    }
                    log::warn!("hotplug monitor stopped: {e}");
                    return;
                }
                if let Some(ev) = parse(&buf[..n as usize]) {
                    if ev.subsystem == "hidraw" && ev.action != Action::Other {
                        on_event(ev);
                    }
                }
            }
        })?;
    log::info!("hotplug: netlink group {group}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kernel_message() {
        let m = b"add@/devices/pci0000:00/usb1/1-2/1-2:1.1/0003:373B:1040.0007/hidraw/hidraw5\0ACTION=add\0DEVPATH=/devices/x\0SUBSYSTEM=hidraw\0DEVNAME=hidraw5\0SEQNUM=4242\0";
        assert_eq!(
            parse(m),
            Some(Uevent {
                action: Action::Add,
                subsystem: "hidraw".into(),
                devname: Some("hidraw5".into())
            })
        );
    }

    #[test]
    fn parses_udev_message() {
        let props = b"ACTION=remove\0SUBSYSTEM=hidraw\0DEVNAME=/dev/hidraw2\0";
        let mut m = Vec::new();
        m.extend_from_slice(b"libudev\0");
        m.extend_from_slice(&0xfeed_cafe_u32.to_be_bytes());
        m.extend_from_slice(&40u32.to_ne_bytes()); // header size
        m.extend_from_slice(&40u32.to_ne_bytes()); // properties offset
        m.extend_from_slice(&(props.len() as u32).to_ne_bytes());
        m.resize(40, 0);
        m.extend_from_slice(props);
        let ev = parse(&m).unwrap();
        assert_eq!(ev.action, Action::Remove);
        assert_eq!(ev.devname.as_deref(), Some("/dev/hidraw2"));
    }

    #[test]
    fn ignores_garbage() {
        assert_eq!(parse(b"libudev\0\x00\x00"), None);
        assert_eq!(parse(b"no header here"), None);
        let mut bad = b"libudev\0".to_vec();
        bad.extend_from_slice(&[
            0xfe, 0xed, 0xca, 0xfe, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0,
        ]);
        assert_eq!(parse(&bad), None);
    }

    #[test]
    fn socket_opens() {
        // Netlink may be unavailable in some sandboxes; it must fail cleanly, never panic.
        let _ = open(KERNEL_GROUP);
    }
}

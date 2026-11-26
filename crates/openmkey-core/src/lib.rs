//! # openmkey-core
//!
//! Device abstraction layer for OpenMKey:
//! * [`model`] — capabilities, state and settings shared by every driver,
//! * [`device`] — `Device` / `MouseDevice` / `KeyboardDevice` / `Driver` traits,
//! * [`registry`] — VID:PID database,
//! * [`drivers`] — native protocols (ATK/VXE/Pulsar, Logitech HID++, Razer, QMK VIA/Vial)
//!   and D-Bus bridges (ratbagd, OpenRazer),
//! * [`udev`] — rule generation and the privileged install helper,
//! * [`hotplug`] — netlink hot-plug monitor, [`conflicts`] — overlapping tools,
//! * [`i18n`] — French / English strings,
//! * [`profiles`] + [`appwatch`] — software profiles switched per application,
//! * [`macros`] — macro IR, on-device encoders and uinput playback.

pub mod appwatch;
pub mod conflicts;
pub mod device;
pub mod drivers;
pub mod hid;
pub mod hotplug;
pub mod i18n;
pub mod keycodes;
pub mod kle;
pub mod macros;
pub mod manager;
pub mod model;
pub mod profiles;
pub mod registry;
pub mod udev;

pub use device::{Device, Driver, KeyboardDevice, MouseDevice};
pub use manager::{DeviceManager, ProbeOptions};
pub use model::*;

/// Space-separated upper-case hex dump.
pub fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse "08 03 00 ff" / "0x08,0x03" into bytes.
pub fn parse_hex(s: &str) -> Option<Vec<u8>> {
    s.split(|c: char| c.is_whitespace() || c == ',' || c == ':')
        .filter(|t| !t.is_empty())
        .map(|t| u8::from_str_radix(t.trim_start_matches("0x").trim_start_matches("0X"), 16).ok())
        .collect()
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

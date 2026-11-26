//! VID:PID registry: vendor names, known models and the driver that should handle them.

use crate::model::DeviceKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverHint {
    /// ATK / VXE / VGN / Pulsar / Kysona nRF52840 family (17-byte report 0x08, EEPROM map).
    AtkNrf,
    /// Logitech HID++ 1.0/2.0 (receivers and direct devices).
    HidPP,
    /// Razer 90-byte feature-report protocol (OpenRazer documentation).
    Razer,
    /// QMK VIA / Vial raw HID (usage page 0xFF60).
    Via,
    /// Supported by libratbag (ratbagd D-Bus bridge).
    Ratbag,
    /// No native protocol known yet.
    Unknown,
}

pub struct Vendor {
    pub vid: u16,
    pub name: &'static str,
    pub hint: DriverHint,
}

pub struct Model {
    pub vid: u16,
    pub pid: u16,
    pub name: &'static str,
    pub kind: DeviceKind,
    pub hint: DriverHint,
    /// Driver specific quirk (e.g. Razer transaction id, max DPI ×100, max polling).
    pub quirk: u32,
}

use DeviceKind::*;
use DriverHint::*;

pub const VENDORS: &[Vendor] = &[
    Vendor {
        vid: 0x046D,
        name: "Logitech",
        hint: HidPP,
    },
    Vendor {
        vid: 0x1532,
        name: "Razer",
        hint: Razer,
    },
    Vendor {
        vid: 0x3554,
        name: "Compx (Pulsar · ATK · VXE · VGN · Kysona)",
        hint: AtkNrf,
    },
    Vendor {
        vid: 0x373B,
        name: "ATK / VXE",
        hint: AtkNrf,
    },
    Vendor {
        vid: 0x3434,
        name: "Keychron",
        hint: Via,
    },
    Vendor {
        vid: 0x1038,
        name: "SteelSeries",
        hint: Ratbag,
    },
    Vendor {
        vid: 0x258A,
        name: "Sinowealth (Glorious · Genesis · …)",
        hint: Ratbag,
    },
    Vendor {
        vid: 0x320F,
        name: "Glorious",
        hint: Ratbag,
    },
    Vendor {
        vid: 0x1E7D,
        name: "Roccat / Turtle Beach",
        hint: Ratbag,
    },
    Vendor {
        vid: 0x0B05,
        name: "ASUS ROG",
        hint: Ratbag,
    },
    Vendor {
        vid: 0x1B1C,
        name: "Corsair",
        hint: Unknown,
    },
    Vendor {
        vid: 0x3367,
        name: "Endgame Gear",
        hint: Unknown,
    },
    Vendor {
        vid: 0x0951,
        name: "HyperX",
        hint: Unknown,
    },
    Vendor {
        vid: 0x03F0,
        name: "HP / HyperX",
        hint: Unknown,
    },
    Vendor {
        vid: 0x25A7,
        name: "Redragon (Holtek)",
        hint: Unknown,
    },
    Vendor {
        vid: 0x04D9,
        name: "Holtek",
        hint: Unknown,
    },
    Vendor {
        vid: 0x0C45,
        name: "Microdia / SONiX",
        hint: Unknown,
    },
    Vendor {
        vid: 0x31E3,
        name: "Wooting",
        hint: Unknown,
    },
    Vendor {
        vid: 0x1915,
        name: "Nordic Semiconductor (nRF)",
        hint: AtkNrf,
    },
    Vendor {
        vid: 0x05AC,
        name: "Apple",
        hint: Unknown,
    },
    Vendor {
        vid: 0x045E,
        name: "Microsoft",
        hint: Unknown,
    },
    Vendor {
        vid: 0x1A2C,
        name: "China Resource Semico",
        hint: Unknown,
    },
    Vendor {
        vid: 0x093A,
        name: "PixArt",
        hint: Unknown,
    },
    Vendor {
        vid: 0x342D,
        name: "Epomaker / Hangsheng",
        hint: Via,
    },
    Vendor {
        vid: 0x36B0,
        name: "NuPhy",
        hint: Via,
    },
    Vendor {
        vid: 0xFEED,
        name: "QMK (VID générique)",
        hint: Via,
    },
    Vendor {
        vid: 0x4653,
        name: "QMK",
        hint: Via,
    },
    Vendor {
        vid: 0x5345,
        name: "QMK",
        hint: Via,
    },
    Vendor {
        vid: 0x8968,
        name: "QMK",
        hint: Via,
    },
];

pub const MODELS: &[Model] = &[
    // --- ATK / VXE / VGN / Pulsar (nRF52840 family) -----------------------
    Model {
        vid: 0x3554,
        pid: 0xF507,
        name: "Pulsar (filaire)",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    Model {
        vid: 0x3554,
        pid: 0xF508,
        name: "Pulsar (dongle 1K)",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    Model {
        vid: 0x3554,
        pid: 0xF509,
        name: "Pulsar (dongle 4K)",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    Model {
        vid: 0x3554,
        pid: 0xF57A,
        name: "Kysona M600 (dongle)",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    Model {
        vid: 0x3554,
        pid: 0xF57B,
        name: "Kysona M600 (filaire)",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    Model {
        vid: 0x3554,
        pid: 0xF58F,
        name: "ATK VXE R1 SE+",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    Model {
        vid: 0x373B,
        pid: 0x103F,
        name: "VXE MAD R (filaire)",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    Model {
        vid: 0x373B,
        pid: 0x1040,
        name: "VXE MAD R (sans fil)",
        kind: Mouse,
        hint: AtkNrf,
        quirk: 0,
    },
    // --- Logitech receivers ---------------------------------------------------
    Model {
        vid: 0x046D,
        pid: 0xC52B,
        name: "Récepteur Unifying",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC534,
        name: "Récepteur Nano",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC539,
        name: "Récepteur LIGHTSPEED",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC53A,
        name: "Récepteur LIGHTSPEED (POWERPLAY)",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC53F,
        name: "Récepteur LIGHTSPEED",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC547,
        name: "Récepteur LIGHTSPEED",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC548,
        name: "Récepteur Logi Bolt",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC54D,
        name: "Récepteur LIGHTSPEED",
        kind: Receiver,
        hint: HidPP,
        quirk: 0,
    },
    // --- Logitech wired / direct ----------------------------------------------
    Model {
        vid: 0x046D,
        pid: 0xC08B,
        name: "G502 HERO",
        kind: Mouse,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC08D,
        name: "G502 LIGHTSPEED (filaire)",
        kind: Mouse,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC088,
        name: "G Pro Wireless (filaire)",
        kind: Mouse,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC092,
        name: "G203 LIGHTSYNC",
        kind: Mouse,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC094,
        name: "PRO X SUPERLIGHT (filaire)",
        kind: Mouse,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC09D,
        name: "G102 LIGHTSYNC",
        kind: Mouse,
        hint: HidPP,
        quirk: 0,
    },
    Model {
        vid: 0x046D,
        pid: 0xC332,
        name: "G502 Proteus Spectrum",
        kind: Mouse,
        hint: HidPP,
        quirk: 0,
    },
    // --- Razer (quirk = transaction id) ----------------------------------------
    Model {
        vid: 0x1532,
        pid: 0x0078,
        name: "Viper",
        kind: Mouse,
        hint: Razer,
        quirk: 0x3F,
    },
    Model {
        vid: 0x1532,
        pid: 0x007A,
        name: "Viper Ultimate (filaire)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x3F,
    },
    Model {
        vid: 0x1532,
        pid: 0x007B,
        name: "Viper Ultimate (sans fil)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x3F,
    },
    Model {
        vid: 0x1532,
        pid: 0x0084,
        name: "DeathAdder V2",
        kind: Mouse,
        hint: Razer,
        quirk: 0x3F,
    },
    Model {
        vid: 0x1532,
        pid: 0x008C,
        name: "DeathAdder V2 Mini",
        kind: Mouse,
        hint: Razer,
        quirk: 0x3F,
    },
    Model {
        vid: 0x1532,
        pid: 0x0085,
        name: "Basilisk V2",
        kind: Mouse,
        hint: Razer,
        quirk: 0x3F,
    },
    Model {
        vid: 0x1532,
        pid: 0x0099,
        name: "Basilisk V3",
        kind: Mouse,
        hint: Razer,
        quirk: 0x1F,
    },
    Model {
        vid: 0x1532,
        pid: 0x00A5,
        name: "Viper V2 Pro (filaire)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x1F,
    },
    Model {
        vid: 0x1532,
        pid: 0x00A6,
        name: "Viper V2 Pro (sans fil)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x1F,
    },
    Model {
        vid: 0x1532,
        pid: 0x00B6,
        name: "DeathAdder V3 Pro (filaire)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x1F,
    },
    Model {
        vid: 0x1532,
        pid: 0x00B7,
        name: "DeathAdder V3 Pro (sans fil)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x1F,
    },
    Model {
        vid: 0x1532,
        pid: 0x00C0,
        name: "Viper V3 Pro (filaire)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x1F,
    },
    Model {
        vid: 0x1532,
        pid: 0x00C1,
        name: "Viper V3 Pro (sans fil)",
        kind: Mouse,
        hint: Razer,
        quirk: 0x1F,
    },
];

pub fn vendor(vid: u16) -> Option<&'static Vendor> {
    VENDORS.iter().find(|v| v.vid == vid)
}

pub fn vendor_name(vid: u16) -> String {
    vendor(vid)
        .map(|v| v.name.to_string())
        .unwrap_or_else(|| format!("Fabricant {vid:04x}"))
}

/// Model name in the interface language ("Récepteur LIGHTSPEED" → "LIGHTSPEED receiver").
pub fn display_name(m: &'static Model) -> String {
    if crate::i18n::is_en() {
        if let Some(rest) = m.name.strip_prefix("Récepteur ") {
            return format!("{rest} receiver");
        }
        return m
            .name
            .replace(" sans fil", " wireless")
            .replace("VID générique", "generic VID");
    }
    m.name.to_string()
}

pub fn model(vid: u16, pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.vid == vid && m.pid == pid)
}

pub fn hint(vid: u16, pid: u16) -> DriverHint {
    model(vid, pid)
        .map(|m| m.hint)
        .or_else(|| vendor(vid).map(|v| v.hint))
        .unwrap_or(DriverHint::Unknown)
}

/// VIDs that deserve a udev rule (configurable gaming peripherals).
pub fn udev_vids() -> Vec<u16> {
    let mut v: Vec<u16> = VENDORS
        .iter()
        .map(|v| v.vid)
        .filter(|v| *v != 0x05AC && *v != 0x045E)
        .collect();
    v.sort();
    v.dedup();
    v
}

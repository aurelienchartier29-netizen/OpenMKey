//! QMK VIA / Vial raw-HID protocol (usage page 0xFF60, usage 0x61, 32-byte reports).
//!
//! Layout: Vial boards embed their definition (LZMA-compressed JSON); VIA boards need the
//! definition file, looked up in `~/.config/openmkey/via/<vid>_<pid>.json` or loaded from the UI.

use crate::device::{Device, RawAccess};
use crate::hid::{HidHandle, HidInterface};
use crate::macros::{decode_via, encode_via, Macro};
use crate::manager::ProbeContext;
use crate::model::*;
use crate::registry;
use anyhow::{anyhow, bail, Result};
use std::time::Duration;

mod id {
    pub const PROTOCOL_VERSION: u8 = 0x01;
    pub const GET_KEYBOARD_VALUE: u8 = 0x02;
    pub const SET_KEYCODE: u8 = 0x05;
    pub const MACRO_COUNT: u8 = 0x0C;
    pub const MACRO_SIZE: u8 = 0x0D;
    pub const MACRO_GET: u8 = 0x0E;
    pub const MACRO_SET: u8 = 0x0F;
    pub const LAYER_COUNT: u8 = 0x11;
    pub const KEYMAP_GET_BUFFER: u8 = 0x12;
    pub const VIAL: u8 = 0xFE;
    pub const UNHANDLED: u8 = 0xFF;
}

pub struct ViaDriver;

impl crate::device::Driver for ViaDriver {
    fn id(&self) -> &'static str {
        "via"
    }
    fn name(&self) -> &'static str {
        "QMK VIA / Vial"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        let mut out: Vec<Box<dyn Device>> = Vec::new();
        let cands: Vec<HidInterface> = ctx
            .unclaimed()
            .filter(|i| i.usage_page == 0xFF60 && i.usage == 0x61)
            .cloned()
            .collect();
        for iface in cands {
            if ctx.is_claimed(iface.vid, iface.pid) {
                continue;
            }
            match ViaDevice::open(ctx.api, &iface) {
                Ok(d) => {
                    ctx.claim(iface.vid, iface.pid);
                    out.push(Box::new(d));
                }
                Err(e) => log::debug!("via {}: {e:#}", iface.path),
            }
        }
        out
    }
}

pub struct ViaDevice {
    h: HidHandle,
    info: DeviceInfo,
    caps: Capabilities,
    protocol: u16,
    layout: Option<KeyboardLayout>,
    macro_count: u8,
    macro_size: u16,
}

impl ViaDevice {
    fn open(api: &hidapi::HidApi, iface: &HidInterface) -> Result<Self> {
        let h = HidHandle::open(api, iface)?;
        let mut d = Self {
            h,
            info: DeviceInfo {
                id: format!("via:{}", iface.path),
                name: if iface.product.is_empty() {
                    crate::tr!("Clavier QMK", "QMK keyboard").into()
                } else {
                    iface.product.clone()
                },
                vendor: if iface.manufacturer.is_empty() {
                    registry::vendor_name(iface.vid)
                } else {
                    iface.manufacturer.clone()
                },
                vid: iface.vid,
                pid: iface.pid,
                kind: DeviceKind::Keyboard,
                connection: if iface.bus == crate::hid::Bus::Bluetooth {
                    Connection::Bluetooth
                } else {
                    Connection::Usb
                },
                driver: "QMK VIA".into(),
                support: SupportLevel::Native,
                firmware: None,
                serial: (!iface.serial.is_empty()).then(|| iface.serial.clone()),
                path: Some(iface.path.clone()),
                notes: vec![],
            },
            caps: Capabilities::default(),
            protocol: 0,
            layout: None,
            macro_count: 0,
            macro_size: 0,
        };
        let r = d.cmd(&[id::PROTOCOL_VERSION])?;
        if r[0] == id::UNHANDLED {
            bail!("no VIA protocol");
        }
        d.protocol = u16::from_be_bytes([r[1], r[2]]);
        d.info.firmware = Some(format!("VIA protocole {}", d.protocol));
        if let Ok(r) = d.cmd(&[id::GET_KEYBOARD_VALUE, 0x04]) {
            if r[0] != id::UNHANDLED {
                d.info.firmware = Some(format!(
                    "VIA protocole {} · firmware 0x{:08X}",
                    d.protocol,
                    u32::from_be_bytes([r[2], r[3], r[4], r[5]])
                ));
            }
        }
        let layers = d.cmd(&[id::LAYER_COUNT]).map(|r| r[1]).unwrap_or(4).max(1);
        // Definition: Vial (embedded) → user file → none.
        let def = d.vial_definition().inspect(|_| {
            d.info.driver = "QMK Vial".into();
        });
        let def = def.or_else(|| Self::user_definition(iface.vid, iface.pid));
        let (rows, cols) = if let Some(v) = def.as_ref().and_then(crate::kle::parse_via_definition)
        {
            let (layout, r, c) = v;
            if !layout.name.is_empty() && iface.product.is_empty() {
                d.info.name = layout.name.clone();
            }
            d.layout = Some(layout);
            (r, c)
        } else {
            d.info.notes.push(crate::tr!(
                "Définition VIA introuvable : placez {:04x}_{:04x}.json dans {}/via/ ou chargez-la depuis l'onglet Clavier.",
                "VIA definition not found: put {:04x}_{:04x}.json in {}/via/ or load it from the keyboard page.",
                iface.vid,
                iface.pid,
                crate::profiles::config_dir().display()
            ));
            (0, 0)
        };
        d.macro_count = d.cmd(&[id::MACRO_COUNT]).map(|r| r[1]).unwrap_or(0);
        d.macro_size = d
            .cmd(&[id::MACRO_SIZE])
            .map(|r| u16::from_be_bytes([r[1], r[2]]))
            .unwrap_or(0);
        d.caps = Capabilities {
            keyboard: Some(KeyboardCaps {
                layers,
                rows,
                cols,
                encoders: 0,
                actuation: None,
                rapid_trigger: false,
                macro_bytes: d.macro_size,
            }),
            macros: (d.macro_count > 0).then_some(MacroCaps {
                slots: d.macro_count,
                max_steps: d.macro_size / 3,
                onboard: true,
            }),
            raw_hid: true,
            ..Default::default()
        };
        Ok(d)
    }

    fn user_definition(vid: u16, pid: u16) -> Option<serde_json::Value> {
        let p = crate::profiles::config_dir()
            .join("via")
            .join(format!("{vid:04x}_{pid:04x}.json"));
        let s = std::fs::read_to_string(p).ok()?;
        serde_json::from_str(&s).ok()
    }

    /// Store a user-provided VIA JSON definition and reload the layout.
    pub fn install_definition(vid: u16, pid: u16, json_path: &str) -> Result<()> {
        let s = std::fs::read_to_string(json_path)?;
        let v: serde_json::Value = serde_json::from_str(&s)?;
        crate::kle::parse_via_definition(&v)
            .ok_or_else(|| anyhow!("fichier sans matrice / layouts.keymap"))?;
        let dir = crate::profiles::config_dir().join("via");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{vid:04x}_{pid:04x}.json")), s)?;
        Ok(())
    }

    fn cmd(&self, data: &[u8]) -> Result<Vec<u8>> {
        let mut msg = [0u8; 33];
        msg[1..1 + data.len().min(32)].copy_from_slice(&data[..data.len().min(32)]);
        self.h.drain();
        self.h.write(&msg)?;
        let first = data[0];
        let r = self.h.read_until(32, Duration::from_millis(500), |r| {
            r.len() >= 32 && (r[0] == first || r[0] == id::UNHANDLED)
        })?;
        Ok(r)
    }

    /// Send a command and return the next 32-byte report whatever its first byte.
    fn cmd_any(&self, data: &[u8]) -> Result<Vec<u8>> {
        let mut msg = [0u8; 33];
        msg[1..1 + data.len().min(32)].copy_from_slice(&data[..data.len().min(32)]);
        self.h.drain();
        self.h.write(&msg)?;
        self.h
            .read_until(32, Duration::from_millis(500), |r| r.len() >= 32)
    }

    fn vial_definition(&self) -> Option<serde_json::Value> {
        // Vial answers with its protocol version (LE u32) + 8-byte UID; stock VIA answers 0xFF.
        let r = self.cmd_any(&[id::VIAL, 0x00]).ok()?;
        if r[0] == id::UNHANDLED || r[0] == id::VIAL {
            return None;
        }
        let size = self
            .cmd_any(&[id::VIAL, 0x01])
            .ok()
            .map(|r| u32::from_le_bytes([r[0], r[1], r[2], r[3]]))?;
        if size == 0 || size > 1 << 20 {
            return None;
        }
        let mut blob = Vec::with_capacity(size as usize);
        let mut page: u16 = 0;
        while blob.len() < size as usize {
            let mut msg = [0u8; 33];
            msg[1] = id::VIAL;
            msg[2] = 0x02;
            msg[3..5].copy_from_slice(&page.to_le_bytes());
            self.h.drain();
            self.h.write(&msg).ok()?;
            let mut buf = [0u8; 32];
            let n = self.h.read_timeout(&mut buf, 500).ok()?;
            if n == 0 {
                return None;
            }
            blob.extend_from_slice(&buf[..n]);
            page += 1;
        }
        blob.truncate(size as usize);
        let mut out = Vec::new();
        let mut rd = std::io::Cursor::new(&blob);
        if lzma_rs::xz_decompress(&mut rd, &mut out).is_err() {
            out.clear();
            let mut rd = std::io::Cursor::new(&blob);
            lzma_rs::lzma_decompress(&mut rd, &mut out).ok()?;
        }
        serde_json::from_slice(&out).ok()
    }

    fn read_keymap(&self, layers: u8, rows: u8, cols: u8) -> Result<Keymap> {
        let total = layers as usize * rows as usize * cols as usize * 2;
        let mut buf = Vec::with_capacity(total);
        let mut off = 0usize;
        while off < total {
            let n = (total - off).min(28) as u8;
            let r = self.cmd(&[id::KEYMAP_GET_BUFFER, (off >> 8) as u8, off as u8, n])?;
            buf.extend_from_slice(&r[4..4 + n as usize]);
            off += n as usize;
        }
        let per = rows as usize * cols as usize;
        let layers_v = (0..layers as usize)
            .map(|l| {
                (0..per)
                    .map(|k| {
                        u16::from_be_bytes([buf[(l * per + k) * 2], buf[(l * per + k) * 2 + 1]])
                    })
                    .collect()
            })
            .collect();
        Ok(Keymap {
            rows,
            cols,
            layers: layers_v,
        })
    }

    fn read_macros(&self) -> Result<Vec<Macro>> {
        if self.macro_count == 0 || self.macro_size == 0 {
            return Ok(vec![]);
        }
        let mut buf = Vec::new();
        let mut off = 0u16;
        let mut zeros = 0;
        while off < self.macro_size && zeros < self.macro_count {
            let n = (self.macro_size - off).min(28) as u8;
            let r = self.cmd(&[id::MACRO_GET, (off >> 8) as u8, off as u8, n])?;
            let chunk = &r[4..4 + n as usize];
            zeros += chunk.iter().filter(|b| **b == 0).count() as u8;
            buf.extend_from_slice(chunk);
            off += n as u16;
        }
        Ok(buf
            .split(|b| *b == 0)
            .take(self.macro_count as usize)
            .enumerate()
            .map(|(i, m)| decode_via(m, format!("M{i}")))
            .collect())
    }

    fn write_macros(&self, macros: &[Macro]) -> Result<()> {
        let mut buf = Vec::new();
        for m in macros.iter().take(self.macro_count as usize) {
            buf.extend(encode_via(m));
            buf.push(0);
        }
        while buf.len() < self.macro_count as usize {
            buf.push(0);
        }
        if buf.len() > self.macro_size as usize {
            bail!(
                "macros trop longues ({} / {} octets)",
                buf.len(),
                self.macro_size
            );
        }
        for (i, chunk) in buf.chunks(28).enumerate() {
            let off = (i * 28) as u16;
            let mut msg = vec![
                id::MACRO_SET,
                (off >> 8) as u8,
                off as u8,
                chunk.len() as u8,
            ];
            msg.extend_from_slice(chunk);
            self.cmd(&msg)?;
        }
        Ok(())
    }
}

impl Device for ViaDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        let mut s = DeviceState::default();
        let k = self.caps.keyboard.clone().unwrap_or_default();
        if k.rows > 0 && k.cols > 0 {
            s.keymap = Some(self.read_keymap(k.layers, k.rows, k.cols)?);
            s.layout = self
                .layout
                .clone()
                .or_else(|| Some(KeyboardLayout::grid(k.rows, k.cols)));
        }
        s.macros = self.read_macros().unwrap_or_default();
        Ok(s)
    }
    fn apply(&mut self, st: &Setting) -> Result<()> {
        match st {
            Setting::Keycode {
                layer,
                row,
                col,
                code,
            } => {
                self.cmd(&[
                    id::SET_KEYCODE,
                    *layer,
                    *row,
                    *col,
                    (*code >> 8) as u8,
                    *code as u8,
                ])?;
                Ok(())
            }
            Setting::Macro { slot, value } => {
                let mut all = self.read_macros()?;
                while all.len() <= *slot as usize {
                    all.push(Macro::default());
                }
                all[*slot as usize] = value.clone();
                self.write_macros(&all)
            }
            other => bail!("{} : non pris en charge par VIA", other.describe()),
        }
    }
    fn raw_access(&mut self) -> Option<&mut dyn RawAccess> {
        Some(&mut self.h)
    }
    fn release(&mut self) {
        self.h.release();
    }
}

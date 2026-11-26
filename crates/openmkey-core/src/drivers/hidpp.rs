//! Logitech HID++ 2.0 (public Logitech specifications, also used by Solaar / libratbag).
//!
//! Short report 0x10 (7 bytes), long report 0x11 (20 bytes):
//! `[report, device_index, feature_index, (function << 4) | sw_id, params…]`.
//! Feature indexes are discovered through IRoot (index 0, function 0 getFeature).

use crate::device::{Device, RawAccess};
use crate::hid::{HidHandle, HidInterface};
use crate::manager::ProbeContext;
use crate::model::*;
use crate::registry;
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: u8 = 0x10;
const LONG: u8 = 0x11;
const SW_ID: u8 = 0x0E;

mod feat {
    pub const ROOT: u16 = 0x0000;
    pub const FW_VERSION: u16 = 0x0003;
    pub const NAME: u16 = 0x0005;
    pub const BATTERY_STATUS: u16 = 0x1000;
    pub const BATTERY_VOLTAGE: u16 = 0x1001;
    pub const UNIFIED_BATTERY: u16 = 0x1004;
    pub const ADJUSTABLE_DPI: u16 = 0x2201;
    pub const REPORT_RATE: u16 = 0x8060;
    pub const EXT_REPORT_RATE: u16 = 0x8061;
    pub const ONBOARD_PROFILES: u16 = 0x8100;
}

type Shared = Arc<Mutex<HidHandle>>;

fn request(
    h: &HidHandle,
    idx: u8,
    feature_index: u8,
    function: u8,
    params: &[u8],
) -> Result<Vec<u8>> {
    let mut msg = [0u8; 20];
    msg[0] = LONG;
    msg[1] = idx;
    msg[2] = feature_index;
    msg[3] = (function << 4) | SW_ID;
    msg[4..4 + params.len().min(16)].copy_from_slice(&params[..params.len().min(16)]);
    h.drain();
    h.write(&msg)?;
    let r = h.read_until(64, Duration::from_millis(400), |r| {
        r.len() >= 7
            && (r[0] == SHORT || r[0] == LONG)
            && r[1] == idx
            && ((r[2] == feature_index && r[3] == msg[3]) // reply
                || (r[2] == 0xFF && r[3] == feature_index && r[4] == msg[3]) // HID++ 2.0 error
                || (r[0] == SHORT && r[2] == 0x8F)) // HID++ 1.0 error
    })?;
    if r[2] == 0xFF {
        bail!("erreur HID++ 2.0 0x{:02X}", r[5]);
    }
    if r[2] == 0x8F {
        bail!("erreur HID++ 1.0 0x{:02X}", r[5]);
    }
    Ok(r[4..].to_vec())
}

/// Ping: returns protocol version (major, minor) or error if the slot is empty.
fn ping(h: &HidHandle, idx: u8) -> Result<(u8, u8)> {
    let mut msg = [0u8; 7];
    msg[0] = SHORT;
    msg[1] = idx;
    msg[2] = 0x00;
    msg[3] = 0x10 | SW_ID;
    msg[6] = 0x5A;
    h.drain();
    h.write(&msg)?;
    let r = h.read_until(64, Duration::from_millis(300), |r| {
        r.len() >= 7
            && r[1] == idx
            && ((r[2] == 0x00 && r[3] == msg[3]) || r[2] == 0x8F || r[2] == 0xFF)
    })?;
    if r[2] == 0x8F {
        // ERR_INVALID_SUBID → HID++ 1.0 device present; anything else → no device.
        if r[5] == 0x01 {
            return Ok((1, 0));
        }
        bail!("emplacement vide");
    }
    if r[2] == 0xFF {
        bail!("erreur");
    }
    Ok((r[4], r[5]))
}

pub struct HidppDriver;

impl crate::device::Driver for HidppDriver {
    fn id(&self) -> &'static str {
        "hidpp"
    }
    fn name(&self) -> &'static str {
        "Logitech HID++ 2.0"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        let mut out: Vec<Box<dyn Device>> = Vec::new();
        // Children created by hid-logitech-dj (wireless PIDs 0x4xxx) are reached via the receiver.
        let dj: Vec<(u16, u16)> = ctx
            .unclaimed()
            .filter(|i| i.vid == 0x046D && (0x4000..=0x4FFF).contains(&i.pid))
            .map(|i| (i.vid, i.pid))
            .collect();
        for (v, p) in dj {
            ctx.claim(v, p);
        }
        let cands: Vec<HidInterface> = ctx
            .unclaimed()
            .filter(|i| {
                i.vid == 0x046D
                    && (i.usage_page == 0xFF00 || i.usage_page == 0xFF43)
                    && (i.usage == 1 || i.usage == 2 || i.usage == 0x0202)
            })
            .cloned()
            .collect();
        let mut seen = std::collections::HashSet::new();
        for iface in cands {
            if !seen.insert(iface.path.clone()) || ctx.is_claimed(iface.vid, iface.pid) {
                continue;
            }
            let Ok(h) = HidHandle::open(ctx.api, &iface) else {
                continue;
            };
            let is_receiver = registry::model(iface.vid, iface.pid)
                .map(|m| m.kind == DeviceKind::Receiver)
                .unwrap_or(false)
                || iface.product.to_lowercase().contains("receiver");
            let shared: Shared = Arc::new(Mutex::new(h));
            let slots: Vec<u8> = if is_receiver {
                (1..=6).collect()
            } else {
                vec![0xFF]
            };
            let mut found = false;
            for idx in slots {
                let ver = { ping(&shared.lock().unwrap(), idx) };
                match ver {
                    Ok((major, _)) if major >= 2 => {
                        match HidppDevice::new(shared.clone(), &iface, idx, is_receiver) {
                            Ok(d) => {
                                found = true;
                                out.push(Box::new(d));
                            }
                            Err(e) => log::debug!("hid++ {} idx {idx}: {e:#}", iface.path),
                        }
                    }
                    _ => {}
                }
            }
            if found {
                ctx.claim(iface.vid, iface.pid);
            }
        }
        out
    }
}

pub struct HidppDevice {
    h: Shared,
    idx: u8,
    info: DeviceInfo,
    caps: Capabilities,
    features: HashMap<u16, u8>,
    rate_ext: bool,
    raw: RawProxy,
}

struct RawProxy(Shared);
impl RawAccess for RawProxy {
    fn raw(
        &mut self,
        kind: crate::device::RawKind,
        data: &[u8],
        read_len: usize,
    ) -> Result<Vec<u8>> {
        self.0.lock().unwrap().raw(kind, data, read_len)
    }
}

impl HidppDevice {
    fn new(h: Shared, iface: &HidInterface, idx: u8, via_receiver: bool) -> Result<Self> {
        let mut d = Self {
            h: h.clone(),
            idx,
            info: DeviceInfo {
                id: format!("hidpp:{}:{idx}", iface.path),
                name: String::new(),
                vendor: "Logitech".into(),
                vid: iface.vid,
                pid: iface.pid,
                kind: DeviceKind::Mouse,
                connection: if via_receiver {
                    Connection::Wireless
                } else if iface.bus == crate::hid::Bus::Bluetooth {
                    Connection::Bluetooth
                } else {
                    Connection::Usb
                },
                driver: "Logitech HID++ 2.0".into(),
                support: SupportLevel::Native,
                firmware: None,
                serial: None,
                path: Some(iface.path.clone()),
                notes: vec![],
            },
            caps: Capabilities::default(),
            features: HashMap::new(),
            rate_ext: false,
            raw: RawProxy(h),
        };
        for f in [
            feat::FW_VERSION,
            feat::NAME,
            feat::BATTERY_STATUS,
            feat::BATTERY_VOLTAGE,
            feat::UNIFIED_BATTERY,
            feat::ADJUSTABLE_DPI,
            feat::REPORT_RATE,
            feat::EXT_REPORT_RATE,
            feat::ONBOARD_PROFILES,
        ] {
            if let Ok(i) = d.feature_index(f) {
                d.features.insert(f, i);
            }
        }
        d.info.name = d.read_name().unwrap_or_else(|_| {
            registry::model(iface.vid, iface.pid)
                .map(registry::display_name)
                .unwrap_or_else(|| iface.product.clone())
        });
        d.info.firmware = d.read_firmware().ok();
        d.build_caps()?;
        if d.caps.is_empty() {
            bail!("aucune fonction configurable");
        }
        if via_receiver {
            d.info.notes.push(crate::tr!(
                "Appareil n°{} du récepteur {}",
                "Device #{} of receiver {}",
                idx,
                iface.product
            ));
        }
        d.info.notes.push(
            crate::tr!(
                "Paliers DPI multiples et boutons : activez ratbagd (libratbag) pour la gestion des profils embarqués.",
                "Multiple DPI stages and buttons: start ratbagd (libratbag) to manage onboard profiles."
            )
            .into(),
        );
        Ok(d)
    }

    fn call(&self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>> {
        let fi = *self
            .features
            .get(&feature)
            .ok_or_else(|| anyhow!("fonction 0x{feature:04X} absente"))?;
        request(&self.h.lock().unwrap(), self.idx, fi, function, params)
    }

    fn feature_index(&self, f: u16) -> Result<u8> {
        if f == feat::ROOT {
            return Ok(0);
        }
        let r = request(
            &self.h.lock().unwrap(),
            self.idx,
            0,
            0,
            &[(f >> 8) as u8, f as u8],
        )?;
        if r[0] == 0 {
            bail!("absente");
        }
        Ok(r[0])
    }

    fn read_name(&self) -> Result<String> {
        let len = self.call(feat::NAME, 0, &[])?[0] as usize;
        let mut name = Vec::new();
        while name.len() < len {
            let r = self.call(feat::NAME, 1, &[name.len() as u8])?;
            let take = (len - name.len()).min(16);
            name.extend_from_slice(&r[..take]);
        }
        Ok(String::from_utf8_lossy(&name)
            .trim_end_matches('\0')
            .trim()
            .to_string())
    }

    fn read_firmware(&self) -> Result<String> {
        let r = self.call(feat::FW_VERSION, 1, &[0])?;
        let prefix = String::from_utf8_lossy(&r[1..4]).trim().to_string();
        Ok(format!(
            "{prefix} {:02X}.{:02X}.B{:04X}",
            r[4],
            r[5],
            u16::from_be_bytes([r[6], r[7]])
        ))
    }

    fn dpi_list(&self) -> Result<(u32, u32, u32)> {
        let r = self.call(feat::ADJUSTABLE_DPI, 1, &[0])?;
        let mut vals = Vec::new();
        let mut i = 1;
        while i + 1 < r.len() {
            let v = u16::from_be_bytes([r[i], r[i + 1]]);
            if v == 0 {
                break;
            }
            vals.push(v);
            i += 2;
        }
        // Format: min, 0xE000|step, max   — or an explicit list.
        if vals.len() >= 3 && vals[1] >= 0xE000 {
            return Ok((
                vals[0] as u32,
                *vals.last().unwrap() as u32,
                (vals[1] & 0x1FFF) as u32,
            ));
        }
        let min = vals.iter().copied().min().unwrap_or(400) as u32;
        let max = vals.iter().copied().max().unwrap_or(3200) as u32;
        Ok((min, max, 50))
    }

    fn build_caps(&mut self) -> Result<()> {
        let mut c = Capabilities {
            raw_hid: true,
            ..Default::default()
        };
        if self.features.contains_key(&feat::ADJUSTABLE_DPI) {
            let (min, max, step) = self.dpi_list().unwrap_or((100, 25600, 50));
            c.dpi = Some(DpiCaps {
                min,
                max,
                step,
                min_stages: 1,
                max_stages: 1,
                independent_xy: false,
                stage_colors: false,
            });
        }
        if self.features.contains_key(&feat::EXT_REPORT_RATE) {
            if let Ok(r) = self.call(feat::EXT_REPORT_RATE, 1, &[]) {
                let mask = u16::from_be_bytes([r[0], r[1]]);
                let all = [125, 250, 500, 1000, 2000, 4000, 8000];
                c.polling_rates = all
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(_, v)| *v)
                    .collect();
                self.rate_ext = true;
            }
        } else if self.features.contains_key(&feat::REPORT_RATE) {
            if let Ok(r) = self.call(feat::REPORT_RATE, 0, &[]) {
                c.polling_rates = (0..8)
                    .filter(|b| r[0] & (1 << b) != 0)
                    .map(|b| 1000 / (b + 1))
                    .collect();
                c.polling_rates.sort();
            }
        }
        c.battery = [
            feat::BATTERY_STATUS,
            feat::BATTERY_VOLTAGE,
            feat::UNIFIED_BATTERY,
        ]
        .iter()
        .any(|f| self.features.contains_key(f));
        self.caps = c;
        Ok(())
    }

    fn set_host_mode(&self) {
        if self.features.contains_key(&feat::ONBOARD_PROFILES) {
            let _ = self.call(feat::ONBOARD_PROFILES, 1, &[0x02]);
        }
    }
}

fn voltage_to_percent(mv: u16) -> u8 {
    const T: [(u16, u8); 13] = [
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3646, 5),
        (3579, 2),
        (3500, 0),
    ];
    for w in T.windows(2) {
        let ((v1, p1), (v2, p2)) = (w[0], w[1]);
        if mv >= v1 {
            return p1;
        }
        if mv >= v2 {
            return p2 + ((mv - v2) as u32 * (p1 - p2) as u32 / (v1 - v2) as u32) as u8;
        }
    }
    0
}

impl Device for HidppDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        let mut s = DeviceState::default();
        if self.caps.dpi.is_some() {
            let r = self.call(feat::ADJUSTABLE_DPI, 2, &[0])?;
            let dpi = u16::from_be_bytes([r[1], r[2]]) as u32;
            s.dpi_stages.push(DpiStage {
                x: dpi,
                y: dpi,
                color: STAGE_COLORS[4],
            });
        }
        if self.rate_ext {
            if let Ok(r) = self.call(feat::EXT_REPORT_RATE, 2, &[]) {
                s.polling_hz = [125, 250, 500, 1000, 2000, 4000, 8000]
                    .get(r[0] as usize)
                    .copied();
            }
        } else if self.features.contains_key(&feat::REPORT_RATE) {
            if let Ok(r) = self.call(feat::REPORT_RATE, 1, &[]) {
                s.polling_hz = (r[0] > 0).then(|| 1000 / r[0] as u32);
            }
        }
        s.battery = self.poll().ok().flatten();
        Ok(s)
    }
    fn apply(&mut self, st: &Setting) -> Result<()> {
        match st {
            Setting::Dpi { x, .. } => {
                let c =
                    self.caps.dpi.as_ref().ok_or_else(|| {
                        anyhow!(crate::tr!("DPI non réglable", "DPI not adjustable"))
                    })?;
                let v = RangeCaps::range(c.min, c.max, c.step).snap(*x) as u16;
                self.call(feat::ADJUSTABLE_DPI, 3, &[0, (v >> 8) as u8, v as u8])?;
                Ok(())
            }
            Setting::ActiveStage(_) | Setting::StageCount(_) | Setting::StageColor { .. } => Ok(()),
            Setting::PollingRate(hz) => {
                let attempt = |this: &Self| -> Result<()> {
                    if this.rate_ext {
                        let i = [125, 250, 500, 1000, 2000, 4000, 8000]
                            .iter()
                            .position(|v| v == hz)
                            .ok_or_else(|| {
                                anyhow!(crate::tr!("fréquence invalide", "invalid polling rate"))
                            })?;
                        this.call(feat::EXT_REPORT_RATE, 3, &[i as u8])?;
                    } else {
                        this.call(feat::REPORT_RATE, 2, &[(1000 / hz.max(&125)) as u8])?;
                    }
                    Ok(())
                };
                attempt(self).or_else(|_| {
                    // In onboard-profile mode the rate is locked: switch to host mode and retry.
                    self.set_host_mode();
                    attempt(self)
                })
            }
            other => bail!("{} : non pris en charge en HID++ natif", other.describe()),
        }
    }
    fn poll(&mut self) -> Result<Option<Battery>> {
        if self.features.contains_key(&feat::UNIFIED_BATTERY) {
            let r = self.call(feat::UNIFIED_BATTERY, 1, &[])?;
            return Ok(Some(Battery {
                percent: r[0].min(100),
                charging: matches!(r[2], 1 | 2),
                voltage_mv: None,
            }));
        }
        if self.features.contains_key(&feat::BATTERY_VOLTAGE) {
            let r = self.call(feat::BATTERY_VOLTAGE, 0, &[])?;
            let mv = u16::from_be_bytes([r[0], r[1]]);
            return Ok(Some(Battery {
                percent: voltage_to_percent(mv),
                charging: r[2] & 0x80 != 0,
                voltage_mv: Some(mv),
            }));
        }
        if self.features.contains_key(&feat::BATTERY_STATUS) {
            let r = self.call(feat::BATTERY_STATUS, 0, &[])?;
            return Ok(Some(Battery {
                percent: r[0].min(100),
                charging: matches!(r[2], 1 | 2 | 4),
                voltage_mv: None,
            }));
        }
        Ok(None)
    }
    fn raw_access(&mut self) -> Option<&mut dyn RawAccess> {
        Some(&mut self.raw)
    }
    fn release(&mut self) {
        if let Ok(h) = self.h.lock() {
            h.release();
        }
    }
}

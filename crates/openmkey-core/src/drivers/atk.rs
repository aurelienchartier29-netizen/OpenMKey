//! ATK / VXE / VGN / Pulsar / Kysona — nRF52840 "EEPROM" protocol.
//!
//! Protocol facts used here come from community reverse engineering:
//! * madr (VXE MAD R, Apache-2.0) — github.com/dkbednarczyk/madr
//! * python-pulsar-mouse-tool (Pulsar X2 V2, MIT) — github.com/andrewrabert/python-pulsar-mouse-tool
//! * libatk-rs (ATK command / EEPROM names, GPL-3.0) — github.com/cyberphantom52/libatk-rs
//! * hid-pulsar kernel patch (interface 1, report 0x08, 17 bytes, checksum 0x55 − Σ)
//!
//! Frame (17 bytes): `[0x08, cmd, status, addr_hi, addr_lo, len, data[10], chk]`,
//! `chk = 0x55 − Σ bytes[0..16]`. Every stored setting byte is followed by `0x55 − value`.

use crate::device::{Device, RawAccess};
use crate::hid::{HidHandle, HidInterface};
use crate::manager::ProbeContext;
use crate::model::*;
use crate::registry;
use crate::tr;
use anyhow::{anyhow, bail, Result};
use std::time::Duration;

const REPORT_ID: u8 = 0x08;
const LEN: usize = 17;

mod cmd {
    pub const STATUS: u8 = 0x03; // GetWirelessMouseOnline
    pub const POWER: u8 = 0x04; // GetBatteryLevel
    pub const SET_EEPROM: u8 = 0x07;
    pub const GET_EEPROM: u8 = 0x08;
    pub const RESTORE: u8 = 0x09;
    pub const EVENT: u8 = 0x0A;
    pub const GET_PROFILE: u8 = 0x0E;
    pub const SET_PROFILE: u8 = 0x0F;
    pub const GET_VERSION: u8 = 0x12;
}

mod addr {
    pub const POLLING: u16 = 0x00;
    pub const STAGE_COUNT: u16 = 0x02;
    pub const ACTIVE_STAGE: u16 = 0x04;
    pub const LOD: u16 = 0x0A;
    pub const DPI: u16 = 0x0C; // 4 bytes per stage
    pub const DPI_COLOR: u16 = 0x2C; // 4 bytes per stage
    pub const KEYS: u16 = 0x60; // 4 bytes per key
    pub const DEBOUNCE: u16 = 0xA9;
    pub const MOTION_SYNC: u16 = 0xAB;
    pub const ANGLE_SNAP: u16 = 0xAF;
    pub const RIPPLE: u16 = 0xB1;
    pub const SLEEP: u16 = 0xB7;
    pub const SENSOR_MODE: u16 = 0xB9;
    pub const END: u16 = 0xBC;
    /// Lighting fields (effect 0x4C, brightness 0x4E, speed 0x50, enable 0x52, LED-off timer 0xAD).
    /// They belong to TuxRGB / OpenRGB: OpenMKey reads them but never writes them.
    pub const LIGHTING: [u16; 5] = [0x4C, 0x4E, 0x50, 0x52, 0xAD];
}

fn checksum(bytes: &[u8]) -> u8 {
    0x55u8.wrapping_sub(bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)))
}

pub fn frame(command: u8, address: u16, data: &[u8]) -> [u8; LEN] {
    let mut f = [0u8; LEN];
    f[0] = REPORT_ID;
    f[1] = command;
    f[3] = (address >> 8) as u8;
    f[4] = address as u8;
    f[5] = data.len().min(10) as u8;
    f[6..6 + data.len().min(10)].copy_from_slice(&data[..data.len().min(10)]);
    f[16] = checksum(&f[..16]);
    f
}

/// Polling code ↔ Hz (wired codes shift right; 2K/4K/8K use high bits).
fn polling_code(hz: u32) -> Option<u8> {
    Some(match hz {
        125 => 0x08,
        250 => 0x04,
        500 => 0x02,
        1000 => 0x01,
        2000 => 0x10,
        4000 => 0x20,
        8000 => 0x40,
        _ => return None,
    })
}
fn polling_hz(code: u8) -> Option<u32> {
    [125, 250, 500, 1000, 2000, 4000, 8000]
        .into_iter()
        .find(|hz| polling_code(*hz) == Some(code))
}

/// DPI stage → 3 bytes + checksum. Value = DPI/50 − 1; high bits: x in bits 2-3, y in bits 6-7.
pub fn encode_dpi(x: u32, y: u32) -> [u8; 4] {
    let xv = (x / 50).saturating_sub(1);
    let yv = (y / 50).saturating_sub(1);
    let hi = ((((yv >> 8) & 0x03) << 6) | (((xv >> 8) & 0x0F) << 2)) as u8;
    let b = [xv as u8, yv as u8, hi];
    [b[0], b[1], b[2], checksum(&b)]
}
pub fn decode_dpi(b: &[u8]) -> (u32, u32) {
    let xh = ((b[2] >> 2) & 0x0F) as u32;
    let yh = ((b[2] >> 6) & 0x03) as u32;
    (
        ((xh << 8) | b[0] as u32) * 50 + 50,
        ((yh << 8) | b[1] as u32) * 50 + 50,
    )
}

fn pair(v: u8) -> [u8; 2] {
    [v, 0x55u8.wrapping_sub(v)]
}

#[derive(Clone, Copy)]
struct Profile {
    max_dpi: u32,
    max_stages: usize,
    max_hz: u32,
    sensor_modes: bool,
    debounce_discrete: bool,
    sleep_max: u32,
    onboard_profiles: u8,
    family: &'static str,
}

fn profile_for(vid: u16, pid: u16) -> Profile {
    let base = Profile {
        max_dpi: 26000,
        max_stages: 8,
        max_hz: 8000,
        sensor_modes: true,
        debounce_discrete: false,
        sleep_max: 1800,
        onboard_profiles: 4,
        family: "ATK / VXE",
    };
    match (vid, pid) {
        (0x3554, 0xF507) | (0x3554, 0xF508) => Profile {
            max_stages: 4,
            max_hz: 1000,
            sensor_modes: false,
            sleep_max: 600,
            family: "Pulsar",
            ..base
        },
        (0x3554, 0xF509) => Profile {
            max_stages: 4,
            max_hz: 4000,
            sensor_modes: false,
            sleep_max: 600,
            family: "Pulsar",
            ..base
        },
        (0x373B, _) => Profile {
            max_dpi: 30000,
            debounce_discrete: true,
            ..base
        },
        (0x3554, 0xF57A) | (0x3554, 0xF57B) => Profile {
            family: "Kysona",
            ..base
        },
        _ => base,
    }
}

pub struct AtkDriver;

impl crate::device::Driver for AtkDriver {
    fn id(&self) -> &'static str {
        "atk"
    }
    fn name(&self) -> &'static str {
        "ATK / VXE / VGN / Pulsar (nRF52840)"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        let mut out: Vec<Box<dyn Device>> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let candidates: Vec<HidInterface> = ctx
            .unclaimed()
            .filter(|i| {
                let known = registry::hint(i.vid, i.pid) == registry::DriverHint::AtkNrf;
                (known || (ctx.options.aggressive && i.is_vendor()))
                    && (i.interface == 1 || i.interface == -1)
            })
            .cloned()
            .collect();
        for iface in candidates {
            if !seen.insert(iface.path.clone()) || ctx.is_claimed(iface.vid, iface.pid) {
                continue;
            }
            match AtkDevice::open(ctx.api, &iface) {
                Ok(d) => {
                    ctx.claim(iface.vid, iface.pid);
                    out.push(Box::new(d));
                }
                Err(e) => log::debug!("atk probe {}: {e:#}", iface.path),
            }
        }
        out
    }
}

pub struct AtkDevice {
    h: HidHandle,
    info: DeviceInfo,
    caps: Capabilities,
    prof: Profile,
    mem: Vec<u8>,
}

impl AtkDevice {
    pub fn open(api: &hidapi::HidApi, iface: &HidInterface) -> Result<Self> {
        let h = HidHandle::open(api, iface)?;
        let d = Self::from_handle(h, iface);
        if let Ok(d) = &d {
            d.h.release();
        }
        d
    }

    pub fn from_handle(h: HidHandle, iface: &HidInterface) -> Result<Self> {
        if let Some(desc) = h.report_descriptor() {
            let reps = crate::hid::descriptor_reports(&desc);
            let has = |k: &str| {
                reps.iter()
                    .any(|(id, kind, sz)| *id == REPORT_ID && *kind == k && *sz == LEN - 1)
            };
            if !(has("input") && (has("output") || has("feature"))) {
                bail!("no 16-byte report 0x08");
            }
        }
        let prof = profile_for(iface.vid, iface.pid);
        let mut d = Self {
            h,
            info: Self::make_info(iface, prof),
            caps: Capabilities::default(),
            prof,
            mem: vec![0; 0x200],
        };
        // Fingerprint: the status command must be answered with a valid frame.
        let r = d.transact(cmd::STATUS, 0, &[])?;
        if checksum(&r[..16]) != r[16] {
            bail!("invalid checksum: different protocol");
        }
        if let Ok(v) = d.transact(cmd::GET_VERSION, 0, &[]) {
            let data = &v[6..6 + (v[5] as usize).min(10)];
            if data.iter().any(|b| *b != 0) {
                d.info.firmware = Some(crate::hex(data));
            }
        }
        d.caps = d.build_caps();
        Ok(d)
    }

    fn make_info(iface: &HidInterface, prof: Profile) -> DeviceInfo {
        let model = registry::model(iface.vid, iface.pid);
        let wireless = iface.product.to_lowercase().contains("dongle")
            || iface.product.to_lowercase().contains("receiver")
            || model
                .map(|m| m.name.contains("dongle") || m.name.contains("sans fil"))
                .unwrap_or(false);
        DeviceInfo {
            id: format!("atk:{}", iface.path),
            name: model
                .map(registry::display_name)
                .or_else(|| (!iface.product.is_empty()).then(|| iface.product.clone()))
                .unwrap_or_else(|| tr!("Souris {}", "{} mouse", prof.family)),
            vendor: if iface.manufacturer.is_empty() { prof.family.to_string() } else { iface.manufacturer.clone() },
            vid: iface.vid,
            pid: iface.pid,
            kind: DeviceKind::Mouse,
            connection: if wireless { Connection::Wireless } else { Connection::Usb },
            driver: "ATK/VXE nRF52840 (EEPROM)".into(),
            support: if registry::model(iface.vid, iface.pid).is_some() {
                SupportLevel::Native
            } else {
                SupportLevel::Experimental
            },
            firmware: None,
            serial: (!iface.serial.is_empty()).then(|| iface.serial.clone()),
            path: Some(iface.path.clone()),
            notes: vec![
                tr!(
                    "Protocole issu de la rétro-ingénierie communautaire (madr, python-pulsar-mouse-tool, libatk-rs).",
                    "Protocol from community reverse engineering (madr, python-pulsar-mouse-tool, libatk-rs)."
                )
                .into(),
            ],
        }
    }

    fn build_caps(&self) -> Capabilities {
        let p = self.prof;
        let mut rates = vec![125, 250, 500, 1000, 2000, 4000, 8000];
        rates.retain(|r| *r <= p.max_hz);
        Capabilities {
            dpi: Some(DpiCaps {
                min: 50,
                max: p.max_dpi,
                step: 50,
                min_stages: 1,
                max_stages: p.max_stages,
                independent_xy: true,
                stage_colors: true,
            }),
            polling_rates: rates,
            lod: Some(LodCaps {
                presets: vec![10, 20],
                fine: None,
            }),
            motion_sync: true,
            ripple_control: true,
            angle_snapping: true,
            sensor_modes: if p.sensor_modes {
                vec![
                    tr!("Basique", "Basic").into(),
                    tr!("Compétition", "Competition").into(),
                    tr!("Max (haute vitesse)", "Max (high speed)").into(),
                ]
            } else {
                vec![]
            },
            debounce: Some(if p.debounce_discrete {
                RangeCaps::discrete(&[0, 1, 2, 4, 8, 15, 20])
            } else {
                RangeCaps::range(0, 30, 1)
            }),
            sleep: Some(RangeCaps::range(10, p.sleep_max, 10)),
            battery: true,
            buttons: [
                tr!("Gauche", "Left"),
                tr!("Droit", "Right"),
                tr!("Molette", "Wheel"),
                tr!("Précédent", "Back"),
                tr!("Suivant", "Forward"),
                tr!("Bouton DPI", "DPI button"),
            ]
            .iter()
            .enumerate()
            .map(|(i, n)| ButtonInfo {
                index: i as u8,
                name: n.to_string(),
            })
            .collect(),
            button_presets: vec![
                ButtonAction::Mouse(MouseButton::Left),
                ButtonAction::Mouse(MouseButton::Right),
                ButtonAction::Mouse(MouseButton::Middle),
                ButtonAction::Mouse(MouseButton::Back),
                ButtonAction::Mouse(MouseButton::Forward),
                ButtonAction::DpiCycle,
                ButtonAction::DpiUp,
                ButtonAction::DpiDown,
                ButtonAction::Disabled,
            ],
            onboard_profiles: p.onboard_profiles,
            factory_reset: true,
            raw_hid: true,
            ..Default::default()
        }
    }

    /// Send a frame and wait for the answer carrying the same command.
    fn transact(&self, command: u8, address: u16, data: &[u8]) -> Result<Vec<u8>> {
        let f = frame(command, address, data);
        self.h.drain();
        if self.h.write(&f).is_err() {
            self.h.send_feature(&f)?;
        }
        self.h.read_until(64, Duration::from_millis(250), |r| {
            r.len() >= LEN && r[0] == REPORT_ID && r[1] == command && r[1] != cmd::EVENT
        })
    }

    fn online(&self) -> bool {
        self.transact(cmd::STATUS, 0, &[])
            .map(|r| r[6] == 1)
            .unwrap_or(false)
    }

    fn read_mem(&mut self, start: u16, len: u16) -> Result<()> {
        let mut a = start;
        while a < start + len {
            let n = (start + len - a).min(10) as u8;
            let f = frame(cmd::GET_EEPROM, a, &[0u8; 10][..n as usize]);
            self.h.drain();
            if self.h.write(&f).is_err() {
                self.h.send_feature(&f)?;
            }
            let (hi, lo) = ((a >> 8) as u8, a as u8);
            let r = self.h.read_until(64, Duration::from_millis(250), |r| {
                r.len() >= LEN
                    && r[0] == REPORT_ID
                    && r[1] == cmd::GET_EEPROM
                    && r[3] == hi
                    && r[4] == lo
            })?;
            for i in 0..n as usize {
                self.mem[a as usize + i] = r[6 + i];
            }
            a += n as u16;
        }
        Ok(())
    }

    fn write_mem(&mut self, address: u16, data: &[u8]) -> Result<()> {
        // Hard guard: lighting fields belong to TuxRGB / OpenRGB.
        let range = address..address + data.len() as u16;
        if addr::LIGHTING
            .iter()
            .any(|l| range.contains(l) || range.contains(&(l + 1)))
        {
            bail!("refused: lighting field {address:#06x} is managed by TuxRGB / OpenRGB");
        }
        if self.info.connection == Connection::Wireless && !self.online() {
            bail!(tr!(
                "souris hors ligne ou en veille — bougez-la puis réessayez",
                "mouse offline or asleep — move it and try again"
            ));
        }
        for (i, chunk) in data.chunks(10).enumerate() {
            let a = address + (i * 10) as u16;
            let f = frame(cmd::SET_EEPROM, a, chunk);
            self.h.drain();
            if self.h.write(&f).is_err() {
                self.h.send_feature(&f)?;
            }
            // The mouse acknowledges with an echo; ignore content (always "success").
            let _ = self.h.read_until(64, Duration::from_millis(120), |r| {
                r.len() >= 2 && r[1] == cmd::SET_EEPROM
            });
            for (k, b) in chunk.iter().enumerate() {
                self.mem[a as usize + k] = *b;
            }
        }
        Ok(())
    }

    fn byte(&self, a: u16) -> u8 {
        self.mem[a as usize]
    }

    fn write_byte(&mut self, a: u16, v: u8) -> Result<()> {
        self.write_mem(a, &pair(v))
    }

    fn decode_button(b: &[u8]) -> ButtonAction {
        match b[0] {
            0x00 => ButtonAction::Disabled,
            0x01 => MouseButton::from_mask(b[1])
                .map(ButtonAction::Mouse)
                .unwrap_or(ButtonAction::Raw(b[..3].to_vec())),
            0x02 => match b[1] {
                1 => ButtonAction::DpiCycle,
                2 => ButtonAction::DpiUp,
                3 => ButtonAction::DpiDown,
                _ => ButtonAction::Raw(b[..3].to_vec()),
            },
            0x09 => ButtonAction::ProfileCycle,
            0x0A => ButtonAction::DpiShift((b[1] as u32 + 1) * 50),
            _ => ButtonAction::Raw(b[..3].to_vec()),
        }
    }

    fn encode_button(a: &ButtonAction) -> Result<[u8; 3]> {
        Ok(match a {
            ButtonAction::Disabled => [0x00, 0, 0],
            ButtonAction::Mouse(m) => [0x01, m.mask(), 0],
            ButtonAction::DpiCycle => [0x02, 1, 0],
            ButtonAction::DpiUp => [0x02, 2, 0],
            ButtonAction::DpiDown => [0x02, 3, 0],
            ButtonAction::Raw(r) if r.len() == 3 => [r[0], r[1], r[2]],
            other => bail!(tr!(
                "action « {} » non prise en charge par ce protocole",
                "action “{}” not supported by this protocol",
                other.label()
            )),
        })
    }

    fn default_button(i: u8) -> ButtonAction {
        match i {
            0 => ButtonAction::Mouse(MouseButton::Left),
            1 => ButtonAction::Mouse(MouseButton::Right),
            2 => ButtonAction::Mouse(MouseButton::Middle),
            3 => ButtonAction::Mouse(MouseButton::Back),
            4 => ButtonAction::Mouse(MouseButton::Forward),
            _ => ButtonAction::DpiCycle,
        }
    }
}

impl Device for AtkDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn read_state(&mut self) -> Result<DeviceState> {
        self.read_mem(0, addr::END)?;
        let mut s = DeviceState::default();
        let count = (self.byte(addr::STAGE_COUNT) as usize).clamp(1, self.prof.max_stages);
        for i in 0..count {
            let o = (addr::DPI + 4 * i as u16) as usize;
            let (x, y) = decode_dpi(&self.mem[o..o + 3]);
            let c = (addr::DPI_COLOR + 4 * i as u16) as usize;
            s.dpi_stages.push(DpiStage {
                x,
                y,
                color: Rgb::new(self.mem[c], self.mem[c + 1], self.mem[c + 2]),
            });
        }
        s.active_stage = (self.byte(addr::ACTIVE_STAGE) as usize).min(count - 1);
        s.polling_hz = polling_hz(self.byte(addr::POLLING));
        s.lod_tenths = Some(match self.byte(addr::LOD) {
            2 => 20,
            _ => 10,
        });
        s.debounce_ms = Some(self.byte(addr::DEBOUNCE) as u32);
        s.motion_sync = self.byte(addr::MOTION_SYNC) != 0;
        s.angle_snapping = self.byte(addr::ANGLE_SNAP) != 0;
        s.ripple_control = self.byte(addr::RIPPLE) != 0;
        s.sleep_s = Some(self.byte(addr::SLEEP) as u32 * 10);
        s.sensor_mode = (self.byte(addr::SENSOR_MODE) as usize).min(2);
        for i in 0..self.caps.buttons.len() as u16 {
            let o = (addr::KEYS + 4 * i) as usize;
            let b = &self.mem[o..o + 4];
            s.buttons.push(if b.iter().all(|x| *x == 0xFF) {
                Self::default_button(i as u8)
            } else {
                Self::decode_button(b)
            });
        }
        if let Ok(r) = self.transact(cmd::GET_PROFILE, 0, &[]) {
            s.active_profile = r[6];
        }
        s.battery = self.poll().ok().flatten();
        Ok(s)
    }

    fn apply(&mut self, st: &Setting) -> Result<()> {
        match st {
            Setting::Dpi { stage, x, y } => {
                let caps = self.caps.dpi.as_ref().unwrap();
                if *stage >= caps.max_stages {
                    bail!(tr!("palier hors limites", "stage out of range"));
                }
                let x = RangeCaps::range(caps.min, caps.max, 50).snap(*x);
                let y = RangeCaps::range(caps.min, caps.max, 50).snap(*y);
                self.write_mem(addr::DPI + 4 * *stage as u16, &encode_dpi(x, y))
            }
            Setting::StageColor { stage, color } => {
                let b = [color.r, color.g, color.b];
                self.write_mem(
                    addr::DPI_COLOR + 4 * *stage as u16,
                    &[b[0], b[1], b[2], checksum(&b)],
                )
            }
            Setting::StageCount(n) => {
                let n = (*n).clamp(1, self.prof.max_stages) as u8;
                if self.byte(addr::ACTIVE_STAGE) >= n {
                    self.write_byte(addr::ACTIVE_STAGE, n - 1)?;
                }
                self.write_byte(addr::STAGE_COUNT, n)
            }
            Setting::ActiveStage(i) => {
                let count = self.byte(addr::STAGE_COUNT).max(1);
                if *i as u8 >= count {
                    bail!(tr!(
                        "palier {} inexistant (sur {})",
                        "stage {} does not exist (of {})",
                        i + 1,
                        count
                    ));
                }
                self.write_byte(addr::ACTIVE_STAGE, *i as u8)
            }
            Setting::PollingRate(hz) => {
                let code = polling_code(*hz).ok_or_else(|| {
                    anyhow!(tr!(
                        "fréquence {} Hz invalide",
                        "invalid polling rate {} Hz",
                        hz
                    ))
                })?;
                if *hz > self.prof.max_hz {
                    bail!(tr!(
                        "{} Hz non pris en charge par ce récepteur",
                        "{} Hz not supported by this receiver",
                        hz
                    ));
                }
                self.write_byte(addr::POLLING, code)
            }
            Setting::LiftOff(t) => self.write_byte(addr::LOD, if *t >= 15 { 2 } else { 1 }),
            Setting::MotionSync(b) => self.write_byte(addr::MOTION_SYNC, *b as u8),
            Setting::RippleControl(b) => self.write_byte(addr::RIPPLE, *b as u8),
            Setting::AngleSnapping(b) => self.write_byte(addr::ANGLE_SNAP, *b as u8),
            Setting::SensorMode(m) => self.write_byte(addr::SENSOR_MODE, (*m).min(2) as u8),
            Setting::Debounce(ms) => {
                let v = self.caps.debounce.as_ref().unwrap().snap(*ms);
                self.write_byte(addr::DEBOUNCE, v as u8)
            }
            Setting::SleepTimer(s) => {
                let v = (self.caps.sleep.as_ref().unwrap().snap(*s) / 10).clamp(1, 255) as u8;
                // Only the sleep field: the vendor tool also rewrites the LED-off timer here,
                // which would override TuxRGB's lighting, so OpenMKey leaves it alone.
                self.write_byte(addr::SLEEP, v)
            }
            Setting::Button { index, action } => {
                let b = Self::encode_button(action)?;
                self.write_mem(
                    addr::KEYS + 4 * *index as u16,
                    &[b[0], b[1], b[2], checksum(&b)],
                )
            }
            Setting::ActiveProfile(p) => {
                self.transact(cmd::SET_PROFILE, 0, &[*p])?;
                Ok(())
            }
            Setting::FactoryReset => {
                self.transact(cmd::RESTORE, 0, &[])?;
                Ok(())
            }
            other => bail!(tr!(
                "{} : non pris en charge par ce protocole",
                "{}: not supported by this protocol",
                other.describe()
            )),
        }
    }

    fn poll(&mut self) -> Result<Option<Battery>> {
        let r = self.transact(cmd::POWER, 0, &[])?;
        if r[6] > 100 {
            return Ok(None);
        }
        Ok(Some(Battery {
            percent: r[6],
            charging: r[7] == 1,
            voltage_mv: Some(u16::from_be_bytes([r[8], r[9]])).filter(|v| *v > 0),
        }))
    }

    fn raw_access(&mut self) -> Option<&mut dyn RawAccess> {
        Some(&mut self.h)
    }

    fn release(&mut self) {
        self.h.release();
    }
}

#[cfg(test)]
pub(crate) mod mock {
    //! Simulated ATK mouse: EEPROM in memory, every write recorded.
    use super::*;
    use crate::hid::Transport;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct Sim {
        pub mem: Vec<u8>,
        pub writes: Vec<(u16, Vec<u8>)>,
        pub opens: usize,
        queue: VecDeque<Vec<u8>>,
    }

    pub struct SimTransport(pub Arc<Mutex<Sim>>);

    fn answer(cmd: u8, addr: u16, data: &[u8]) -> Vec<u8> {
        frame(cmd, addr, data).to_vec()
    }

    impl Transport for SimTransport {
        fn write(&mut self, f: &[u8]) -> Result<usize> {
            let mut s = self.0.lock().unwrap();
            assert_eq!(checksum(&f[..16]), f[16], "bad checksum sent");
            let (cmd, addr, len) = (f[1], u16::from_be_bytes([f[3], f[4]]), f[5] as usize);
            let r = match cmd {
                cmd::STATUS => answer(cmd, 0, &[1]),
                cmd::GET_VERSION => answer(cmd, 0, &[0; 4]),
                cmd::POWER => answer(cmd, 0, &[80, 0, 0x0F, 0xA0]),
                cmd::GET_PROFILE => answer(cmd, 0, &[0]),
                cmd::GET_EEPROM => {
                    let d = s.mem[addr as usize..addr as usize + len].to_vec();
                    answer(cmd, addr, &d)
                }
                cmd::SET_EEPROM => {
                    let d = f[6..6 + len].to_vec();
                    s.mem[addr as usize..addr as usize + len].copy_from_slice(&d);
                    s.writes.push((addr, d.clone()));
                    answer(cmd, addr, &d)
                }
                other => panic!("undocumented command {other:#04x} sent"),
            };
            s.queue.push_back(r);
            Ok(f.len())
        }
        fn send_feature(&mut self, _: &[u8]) -> Result<()> {
            bail!("unused")
        }
        fn get_feature(&mut self, _: &mut [u8]) -> Result<usize> {
            bail!("unused")
        }
        fn read_timeout(&mut self, buf: &mut [u8], _ms: i32) -> Result<usize> {
            let mut s = self.0.lock().unwrap();
            match s.queue.pop_front() {
                Some(r) => {
                    buf[..r.len()].copy_from_slice(&r);
                    Ok(r.len())
                }
                None => Ok(0),
            }
        }
    }

    pub fn device(mem: Vec<u8>) -> (AtkDevice, Arc<Mutex<Sim>>) {
        let sim = Arc::new(Mutex::new(Sim {
            mem,
            ..Default::default()
        }));
        let iface = HidInterface {
            path: "/dev/hidraw-sim".into(),
            vid: 0x3554,
            pid: 0xF500,
            interface: 1,
            usage_page: 0xFF02,
            usage: 2,
            product: "Sim".into(),
            manufacturer: "ATK".into(),
            serial: String::new(),
            bus: crate::hid::Bus::Usb,
            release: 0,
        };
        let s2 = sim.clone();
        let h = HidHandle::with_opener(
            iface.clone(),
            Box::new(move || {
                s2.lock().unwrap().opens += 1;
                Ok(Box::new(SimTransport(s2.clone())))
            }),
        );
        let d = AtkDevice::from_handle(h, &iface).unwrap();
        d.h.release();
        (d, sim)
    }

    /// EEPROM image with TuxRGB-style lighting already configured (breathing, 50 %, speed 3).
    pub fn eeprom() -> Vec<u8> {
        let mut m = vec![0u8; 0x200];
        let mut put = |a: u16, v: u8| {
            m[a as usize] = v;
            m[a as usize + 1] = 0x55u8.wrapping_sub(v);
        };
        put(addr::POLLING, 0x01);
        put(addr::STAGE_COUNT, 4);
        put(addr::ACTIVE_STAGE, 1);
        put(addr::LOD, 1);
        put(addr::DEBOUNCE, 4);
        put(addr::SLEEP, 6);
        put(0x4C, 2);
        put(0x4E, 0x80);
        put(0x50, 3);
        put(0x52, 1);
        put(0xAD, 3);
        for (i, dpi) in [400u32, 800, 1600, 3200].iter().enumerate() {
            let e = encode_dpi(*dpi, *dpi);
            let o = addr::DPI as usize + 4 * i;
            m[o..o + 4].copy_from_slice(&e);
            let c = STAGE_COLORS[i];
            let o = addr::DPI_COLOR as usize + 4 * i;
            m[o..o + 4].copy_from_slice(&[c.r, c.g, c.b, checksum(&[c.r, c.g, c.b])]);
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checksums_match_captures() {
        // Battery request from madr: 0x55 - (0x08 + 0x04)
        assert_eq!(frame(cmd::POWER, 0, &[])[16], 0x49);
        // Performance read from madr (0x08 0x08 .. len 6) ends with 0x3F
        let mut f = frame(cmd::GET_EEPROM, 0, &[0; 6]);
        f[16] = checksum(&f[..16]);
        assert_eq!(f[16], 0x3F);
        // Combined polling/stage write from madr ends with 0x41
        let w = frame(cmd::SET_EEPROM, 0, &[0x01, 0x54, 0x04, 0x51, 0x00, 0x55]);
        assert_eq!(w[16], 0x41);
    }
    #[test]
    fn dpi_codec() {
        // Blog example: 800 X / 15000 Y = 0F 2B 10 35
        // madr layout: y high bits in 6-7, x high bits in 2-5
        assert_eq!(encode_dpi(800, 15000), [0x0F, 0x2B, 0x40, 0xDB]);
        for (x, y) in [(50, 50), (800, 1600), (12800, 26000), (30000, 400)] {
            let e = encode_dpi(x, y);
            assert_eq!(decode_dpi(&e), (x, y));
        }
    }

    fn lighting_bytes(m: &[u8]) -> Vec<u8> {
        addr::LIGHTING
            .iter()
            .flat_map(|a| [m[*a as usize], m[*a as usize + 1]])
            .collect()
    }

    /// TuxRGB coexistence: changing DPI, polling rate, stage colours, sleep, buttons… never
    /// writes a lighting field, and every write only covers the field that changed.
    #[test]
    fn never_touches_lighting() {
        let (mut d, sim) = mock::device(mock::eeprom());
        let before = lighting_bytes(&sim.lock().unwrap().mem);
        let caps = d.capabilities().clone();
        let state = d.read_state().unwrap();
        assert_eq!(state.dpi_stages.len(), 4);
        assert_eq!(state.polling_hz, Some(1000));
        let changes = [
            Setting::Dpi {
                stage: 1,
                x: 1200,
                y: 1200,
            },
            Setting::PollingRate(4000),
            Setting::StageColor {
                stage: 1,
                color: Rgb::new(1, 2, 3),
            },
            Setting::SleepTimer(120),
            Setting::Debounce(2),
            Setting::MotionSync(true),
            Setting::Button {
                index: 3,
                action: ButtonAction::DpiCycle,
            },
            Setting::ActiveStage(2),
            Setting::StageCount(3),
        ];
        for c in &changes {
            let c = c.validate(&caps, &state).unwrap();
            d.apply(&c).unwrap();
        }
        let s = sim.lock().unwrap();
        assert_eq!(lighting_bytes(&s.mem), before, "lighting bytes changed");
        for (a, data) in &s.writes {
            let range = *a..*a + data.len() as u16;
            for l in addr::LIGHTING {
                assert!(
                    !range.contains(&l) && !range.contains(&(l + 1)),
                    "write at {a:#x} covers lighting {l:#x}"
                );
            }
            assert!(
                data.len() <= 4,
                "write of {} bytes at {a:#x}: only the changed field may be sent",
                data.len()
            );
        }
    }

    #[test]
    fn read_back_confirms_and_undo_restores() {
        let (mut d, _sim) = mock::device(mock::eeprom());
        let caps = d.capabilities().clone();
        let before = d.read_state().unwrap();
        let change = Setting::Dpi {
            stage: 0,
            x: 900,
            y: 900,
        }
        .validate(&caps, &before)
        .unwrap();
        let undo = before.current_for(&change).unwrap();
        d.apply(&change).unwrap();
        let after = d.read_state().unwrap();
        assert_eq!(after.confirms(&change), Some(true));
        d.apply(&undo).unwrap();
        assert_eq!(d.read_state().unwrap().dpi_stages[0], before.dpi_stages[0]);
    }

    #[test]
    fn rejects_out_of_range() {
        let (mut d, _sim) = mock::device(mock::eeprom());
        let caps = d.capabilities().clone();
        let st = d.read_state().unwrap();
        assert!(Setting::Dpi {
            stage: 0,
            x: 99_999,
            y: 800
        }
        .validate(&caps, &st)
        .is_err());
        assert!(Setting::Dpi {
            stage: 12,
            x: 800,
            y: 800
        }
        .validate(&caps, &st)
        .is_err());
        assert!(Setting::PollingRate(3000).validate(&caps, &st).is_err());
        assert!(Setting::Debounce(500).validate(&caps, &st).is_err());
        assert!(Setting::SensorLed(Rgb::new(1, 1, 1))
            .validate(&caps, &st)
            .is_err());
        // Snapped to the device step.
        assert_eq!(
            Setting::Dpi {
                stage: 0,
                x: 1234,
                y: 1234
            }
            .validate(&caps, &st)
            .unwrap(),
            Setting::Dpi {
                stage: 0,
                x: 1250,
                y: 1250
            }
        );
    }

    #[test]
    fn lighting_writes_are_refused_by_the_driver() {
        let (mut d, sim) = mock::device(mock::eeprom());
        for a in addr::LIGHTING {
            assert!(
                d.write_mem(a, &pair(1)).is_err(),
                "write at {a:#x} accepted"
            );
            assert!(
                d.write_mem(a - 1, &[0, 0, 0]).is_err(),
                "overlapping write before {a:#x} accepted"
            );
        }
        assert!(sim.lock().unwrap().writes.is_empty());
    }

    #[test]
    fn device_is_closed_when_idle() {
        let (mut d, sim) = mock::device(mock::eeprom());
        assert!(!d.h.is_open(), "handle must be released after probing");
        d.read_state().unwrap();
        assert!(d.h.is_open());
        d.release();
        assert!(!d.h.is_open());
        d.apply(&Setting::MotionSync(true)).unwrap();
        d.release();
        assert_eq!(sim.lock().unwrap().opens, 3);
    }
}

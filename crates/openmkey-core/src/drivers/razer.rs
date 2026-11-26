//! Razer mice — 90-byte feature report protocol, as documented by the OpenRazer project.
//!
//! `[status, transaction_id, remaining(2), protocol, data_size, class, id, args[80], crc, 0]`,
//! crc = XOR of bytes 2..88. Responses: status 0x02 = OK, 0x01 busy, 0x03 fail, 0x05 unsupported.

use crate::device::{Device, RawAccess};
use crate::hid::{HidHandle, HidInterface};
use crate::manager::ProbeContext;
use crate::model::*;
use crate::registry;
use anyhow::{anyhow, bail, Result};
use std::time::Duration;

const VARSTORE: u8 = 0x01;

pub fn report(tid: u8, class: u8, id: u8, size: u8, args: &[u8]) -> [u8; 91] {
    let mut r = [0u8; 91]; // r[0] = HID report id 0
    let b = &mut r[1..];
    b[0] = 0x00;
    b[1] = tid;
    b[5] = size;
    b[6] = class;
    b[7] = id;
    b[8..8 + args.len().min(80)].copy_from_slice(&args[..args.len().min(80)]);
    b[88] = b[2..88].iter().fold(0, |a, x| a ^ x);
    r
}

pub struct RazerDriver;

impl crate::device::Driver for RazerDriver {
    fn id(&self) -> &'static str {
        "razer"
    }
    fn name(&self) -> &'static str {
        "Razer (protocole OpenRazer)"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        let mut out: Vec<Box<dyn Device>> = Vec::new();
        let cands: Vec<HidInterface> = ctx
            .unclaimed()
            .filter(|i| i.vid == 0x1532 && i.interface == 0 && i.is_mouse())
            .cloned()
            .collect();
        for iface in cands {
            if ctx.is_claimed(iface.vid, iface.pid) {
                continue;
            }
            match RazerDevice::open(ctx.api, &iface) {
                Ok(d) => {
                    ctx.claim(iface.vid, iface.pid);
                    out.push(Box::new(d));
                }
                Err(e) => log::debug!("razer {}: {e:#}", iface.path),
            }
        }
        out
    }
}

pub struct RazerDevice {
    h: HidHandle,
    tid: u8,
    hyper: bool,
    info: DeviceInfo,
    caps: Capabilities,
}

impl RazerDevice {
    fn open(api: &hidapi::HidApi, iface: &HidInterface) -> Result<Self> {
        let h = HidHandle::open(api, iface)?;
        let model = registry::model(iface.vid, iface.pid);
        let mut d = Self {
            h,
            tid: model
                .map(|m| m.quirk as u8)
                .filter(|q| *q != 0)
                .unwrap_or(0x1F),
            hyper: false,
            info: DeviceInfo {
                id: format!("razer:{}", iface.path),
                name: model
                    .map(registry::display_name)
                    .unwrap_or_else(|| iface.product.clone()),
                vendor: "Razer".into(),
                vid: iface.vid,
                pid: iface.pid,
                kind: DeviceKind::Mouse,
                connection: if model.map(|m| m.name.contains("sans fil")).unwrap_or(false) {
                    Connection::Wireless
                } else {
                    Connection::Usb
                },
                driver: "Razer (OpenRazer)".into(),
                support: if model.is_some() {
                    SupportLevel::Native
                } else {
                    SupportLevel::Experimental
                },
                firmware: None,
                serial: None,
                path: Some(iface.path.clone()),
                notes: vec![crate::tr!(
                    "Protocole documenté par le projet OpenRazer. Éclairage laissé à TuxRGB.",
                    "Protocol documented by the OpenRazer project. Lighting left to TuxRGB."
                )
                .into()],
            },
            caps: Capabilities::default(),
        };
        // Firmware request doubles as protocol fingerprint and transaction-id discovery.
        let fw = d.cmd(0x00, 0x81, 0x02, &[])?;
        d.info.firmware = Some(format!("v{}.{}", fw[0], fw[1]));
        if let Ok(sn) = d.cmd(0x00, 0x82, 0x16, &[]) {
            let s = String::from_utf8_lossy(&sn[..22])
                .trim_matches(char::from(0))
                .trim()
                .to_string();
            if !s.is_empty() {
                d.info.serial = Some(s);
            }
        }
        d.hyper = d.cmd(0x00, 0xC0, 0x01, &[]).is_ok();
        let has_battery = d.cmd(0x07, 0x80, 0x02, &[]).is_ok();
        if has_battery && d.info.connection == Connection::Usb && d.info.name.contains("Pro") {
            d.info.notes.push(
                crate::tr!(
                    "Batterie détectée : en charge via USB.",
                    "Battery detected: charging over USB."
                )
                .into(),
            );
        }
        let name = d.info.name.to_lowercase();
        d.caps = Capabilities {
            dpi: Some(DpiCaps {
                min: 100,
                max: if name.contains("v3 pro") {
                    35000
                } else if name.contains("pro") {
                    30000
                } else {
                    20000
                },
                step: 50,
                min_stages: 1,
                max_stages: 5,
                independent_xy: true,
                stage_colors: false,
            }),
            polling_rates: if d.hyper {
                vec![125, 250, 500, 1000, 2000, 4000, 8000]
            } else {
                vec![125, 500, 1000]
            },
            sleep: has_battery.then(|| RangeCaps::range(60, 900, 30)),
            battery: has_battery,
            raw_hid: true,
            ..Default::default()
        };
        Ok(d)
    }

    fn exchange(&self, tid: u8, class: u8, id: u8, size: u8, args: &[u8]) -> Result<Vec<u8>> {
        let req = report(tid, class, id, size, args);
        self.h.send_feature(&req)?;
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(
                if self.info.connection == Connection::Wireless {
                    8
                } else {
                    2
                },
            ));
            let mut buf = [0u8; 91];
            buf[0] = 0;
            let n = self.h.get_feature(&mut buf)?;
            if n < 90 {
                continue;
            }
            let b = &buf[1..];
            match b[0] {
                0x02 if b[6] == class && b[7] == id => return Ok(b[8..88].to_vec()),
                0x01 | 0x00 => continue,
                0x05 => bail!("commande non prise en charge"),
                0x03 => bail!(crate::tr!("commande refusée", "command refused")),
                0x04 => bail!(crate::tr!(
                    "délai dépassé côté appareil",
                    "device timed out"
                )),
                _ => continue,
            }
        }
        Err(anyhow!(crate::tr!("pas de réponse", "no answer")))
    }

    /// Run a command, auto-detecting the transaction id on first failure.
    fn cmd(&mut self, class: u8, id: u8, size: u8, args: &[u8]) -> Result<Vec<u8>> {
        match self.exchange(self.tid, class, id, size, args) {
            Ok(r) => Ok(r),
            Err(e) => {
                for t in [0x1F, 0x3F, 0xFF, 0x9F] {
                    if t != self.tid {
                        if let Ok(r) = self.exchange(t, class, id, size, args) {
                            self.tid = t;
                            return Ok(r);
                        }
                    }
                }
                Err(e)
            }
        }
    }
}

impl Device for RazerDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        let mut s = DeviceState::default();
        if let Ok(r) = self.cmd(0x04, 0x86, 0x26, &[VARSTORE]) {
            let active = r[1] as usize;
            let count = (r[2] as usize).min(5);
            for (i, color) in STAGE_COLORS.iter().enumerate().take(count) {
                let o = 3 + i * 7;
                let x = u16::from_be_bytes([r[o + 1], r[o + 2]]) as u32;
                let y = u16::from_be_bytes([r[o + 3], r[o + 4]]) as u32;
                s.dpi_stages.push(DpiStage {
                    x,
                    y,
                    color: *color,
                });
            }
            s.active_stage = active.saturating_sub(1).min(count.saturating_sub(1));
        }
        if s.dpi_stages.is_empty() {
            let r = self.cmd(0x04, 0x85, 0x07, &[VARSTORE])?;
            let x = u16::from_be_bytes([r[1], r[2]]) as u32;
            let y = u16::from_be_bytes([r[3], r[4]]) as u32;
            s.dpi_stages.push(DpiStage {
                x,
                y,
                color: STAGE_COLORS[0],
            });
        }
        s.polling_hz = if self.hyper {
            self.cmd(0x00, 0xC0, 0x01, &[])
                .ok()
                .and_then(|r| match r[0] {
                    0x01 => Some(8000),
                    0x02 => Some(4000),
                    0x04 => Some(2000),
                    0x08 => Some(1000),
                    0x10 => Some(500),
                    0x20 => Some(250),
                    0x40 => Some(125),
                    _ => None,
                })
        } else {
            self.cmd(0x00, 0x85, 0x01, &[])
                .ok()
                .and_then(|r| match r[0] {
                    0x01 => Some(1000),
                    0x02 => Some(500),
                    0x08 => Some(125),
                    _ => None,
                })
        };
        if self.caps.sleep.is_some() {
            if let Ok(r) = self.cmd(0x07, 0x83, 0x02, &[]) {
                s.sleep_s = Some(u16::from_be_bytes([r[0], r[1]]) as u32);
            }
        }
        s.battery = self.poll().ok().flatten();
        Ok(s)
    }

    fn apply(&mut self, st: &Setting) -> Result<()> {
        match st {
            Setting::Dpi { .. } | Setting::StageCount(_) | Setting::ActiveStage(_) => {
                let mut s = self.read_state()?;
                match st {
                    Setting::Dpi { stage, x, y } => {
                        while s.dpi_stages.len() <= *stage {
                            s.dpi_stages.push(DpiStage {
                                x: 800,
                                y: 800,
                                color: STAGE_COLORS[0],
                            });
                        }
                        s.dpi_stages[*stage].x = *x;
                        s.dpi_stages[*stage].y = *y;
                    }
                    Setting::StageCount(n) => s.dpi_stages.resize(
                        (*n).clamp(1, 5),
                        DpiStage {
                            x: 1600,
                            y: 1600,
                            color: STAGE_COLORS[0],
                        },
                    ),
                    Setting::ActiveStage(i) => s.active_stage = *i,
                    _ => {}
                }
                let mut args = vec![
                    VARSTORE,
                    (s.active_stage + 1) as u8,
                    s.dpi_stages.len() as u8,
                ];
                for (i, d) in s.dpi_stages.iter().enumerate() {
                    args.push(i as u8 + 1);
                    args.extend((d.x as u16).to_be_bytes());
                    args.extend((d.y as u16).to_be_bytes());
                    args.extend([0, 0]);
                }
                self.cmd(0x04, 0x06, 0x26, &args)?;
                if let Some(d) = s.dpi_stages.get(s.active_stage) {
                    let (x, y) = (d.x as u16, d.y as u16);
                    let mut a = vec![VARSTORE];
                    a.extend(x.to_be_bytes());
                    a.extend(y.to_be_bytes());
                    a.extend([0, 0]);
                    self.cmd(0x04, 0x05, 0x07, &a)?;
                }
                Ok(())
            }
            Setting::PollingRate(hz) => {
                if self.hyper {
                    let code = match hz {
                        8000 => 0x01,
                        4000 => 0x02,
                        2000 => 0x04,
                        1000 => 0x08,
                        500 => 0x10,
                        250 => 0x20,
                        _ => 0x40,
                    };
                    self.cmd(0x00, 0x40, 0x02, &[0x00, code])?;
                } else {
                    let code = match hz {
                        1000 => 0x01,
                        500 => 0x02,
                        _ => 0x08,
                    };
                    self.cmd(0x00, 0x05, 0x01, &[code])?;
                }
                Ok(())
            }
            Setting::SleepTimer(s) => {
                let v = (*s).clamp(60, 900) as u16;
                self.cmd(0x07, 0x03, 0x02, &v.to_be_bytes())?;
                Ok(())
            }
            other => bail!(
                "{} : non pris en charge par le protocole Razer natif",
                other.describe()
            ),
        }
    }

    fn poll(&mut self) -> Result<Option<Battery>> {
        if !self.caps.battery {
            return Ok(None);
        }
        let r = self.cmd(0x07, 0x80, 0x02, &[])?;
        let charging = self
            .cmd(0x07, 0x84, 0x02, &[])
            .map(|c| c[1] == 1)
            .unwrap_or(false);
        Ok(Some(Battery {
            percent: ((r[1] as u32 * 100) / 255) as u8,
            charging,
            voltage_mv: None,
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
mod tests {
    #[test]
    fn crc_is_xor() {
        let r = super::report(0x1F, 0x00, 0x81, 0x02, &[]);
        assert_eq!(r[1 + 88], 0x02 ^ 0x81); // class 0x02, id 0x00, size 0x81
    }
}

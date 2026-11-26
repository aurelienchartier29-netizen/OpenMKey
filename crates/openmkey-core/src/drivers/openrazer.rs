//! OpenRazer daemon bridge (session D-Bus, service `org.razer`).
//! When the daemon is running it owns the devices, so OpenMKey drives them through it.

use crate::device::Device;
use crate::manager::ProbeContext;
use crate::model::*;
use anyhow::{bail, Result};
use zbus::blocking::{Connection, Proxy};
use zbus::proxy::CacheProperties;

const DEST: &str = "org.razer";

fn proxy<'a>(c: &Connection, path: &'a str, iface: &'a str) -> zbus::Result<Proxy<'a>> {
    zbus::blocking::proxy::Builder::<Proxy>::new(c)
        .destination(DEST)?
        .path(path)?
        .interface(iface)?
        .cache_properties(CacheProperties::No)
        .build()
}

/// Is the OpenRazer daemon running on the session bus?
pub fn available() -> bool {
    Connection::session()
        .ok()
        .and_then(|c| {
            let p = zbus::blocking::fdo::DBusProxy::new(&c).ok()?;
            p.name_has_owner(DEST.try_into().ok()?).ok()
        })
        .unwrap_or(false)
}

pub struct OpenRazerDriver {
    conn: Option<Connection>,
    tried: bool,
}

impl OpenRazerDriver {
    pub fn new() -> Self {
        Self {
            conn: None,
            tried: false,
        }
    }
}

impl Default for OpenRazerDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl crate::device::Driver for OpenRazerDriver {
    fn id(&self) -> &'static str {
        "openrazer"
    }
    fn name(&self) -> &'static str {
        "OpenRazer (daemon)"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        if self.conn.is_none() && !self.tried {
            self.tried = true;
            self.conn = Connection::session().ok();
        }
        let Some(conn) = self.conn.clone() else {
            return vec![];
        };
        let serials: Vec<String> = match proxy(&conn, "/org/razer", "razer.devices")
            .and_then(|p| p.call("getDevices", &()))
        {
            Ok(v) => v,
            Err(_) => return vec![],
        };
        let mut out: Vec<Box<dyn Device>> = Vec::new();
        for serial in serials {
            let path = format!("/org/razer/device/{serial}");
            if ctx.is_taken_id(&format!("openrazer:{serial}")) {
                continue;
            }
            match OpenRazerDevice::new(conn.clone(), path, serial) {
                Ok(d) => {
                    if ctx.is_claimed(d.info.vid, d.info.pid) {
                        continue;
                    }
                    ctx.claim(d.info.vid, d.info.pid);
                    out.push(Box::new(d));
                }
                Err(e) => log::debug!("openrazer: {e:#}"),
            }
        }
        out
    }
}

pub struct OpenRazerDevice {
    conn: Connection,
    path: String,
    info: DeviceInfo,
    caps: Capabilities,
    introspection: String,
}

impl OpenRazerDevice {
    fn new(conn: Connection, path: String, serial: String) -> Result<Self> {
        let pathc = path.clone();
        let path_ref: &str = &pathc;
        let misc = proxy(&conn, path_ref, "razer.device.misc")?;
        let name: String = misc.call("getDeviceName", &())?;
        let kind: String = misc
            .call("getDeviceType", &())
            .unwrap_or_else(|_| "mouse".into());
        let fw: String = misc.call("getFirmware", &()).unwrap_or_default();
        let vidpid: Vec<i32> = misc.call("getVidPid", &()).unwrap_or_default();
        let introspection = proxy(&conn, path_ref, "org.freedesktop.DBus.Introspectable")?
            .introspect()
            .unwrap_or_default();
        let has = |i: &str| introspection.contains(&format!("\"{i}\""));
        let mut caps = Capabilities::default();
        if has("razer.device.dpi") {
            let max: i32 = proxy(&conn, path_ref, "razer.device.dpi")?
                .call("maxDPI", &())
                .unwrap_or(16000);
            caps.dpi = Some(DpiCaps {
                min: 100,
                max: max.max(800) as u32,
                step: 50,
                min_stages: 1,
                max_stages: if introspection.contains("getDPIStages") {
                    5
                } else {
                    1
                },
                independent_xy: true,
                stage_colors: false,
            });
        }
        if introspection.contains("setPollRate") {
            caps.polling_rates = misc
                .call::<_, _, Vec<i32>>("getSupportedPollRates", &())
                .map(|v| v.into_iter().map(|x| x as u32).collect())
                .unwrap_or_else(|_| vec![125, 500, 1000]);
        }
        if has("razer.device.power") {
            caps.battery = true;
            if introspection.contains("setIdleTime") {
                caps.sleep = Some(RangeCaps::range(60, 900, 30));
            }
        }
        let info = DeviceInfo {
            id: format!("openrazer:{serial}"),
            name,
            vendor: "Razer".into(),
            vid: *vidpid.first().unwrap_or(&0x1532) as u16,
            pid: *vidpid.get(1).unwrap_or(&0) as u16,
            kind: if kind == "keyboard" {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Mouse
            },
            connection: Connection_::Usb,
            driver: crate::tr!("OpenRazer (démon)", "OpenRazer (daemon)").into(),
            support: SupportLevel::Bridge,
            firmware: (!fw.is_empty()).then_some(fw),
            serial: Some(serial),
            path: None,
            notes: vec![crate::tr!(
                "Piloté via le démon OpenRazer (éclairage laissé à TuxRGB).",
                "Driven through the OpenRazer daemon (lighting left to TuxRGB)."
            )
            .into()],
        };
        Ok(Self {
            conn,
            path,
            info,
            caps,
            introspection,
        })
    }

    fn p(&self, iface: &'static str) -> Result<Proxy<'_>> {
        Ok(proxy(&self.conn, &self.path, iface)?)
    }
}

use crate::model::Connection as Connection_;

impl Device for OpenRazerDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        let mut s = DeviceState::default();
        if self.caps.dpi.is_some() {
            let dpi = self.p("razer.device.dpi")?;
            if self.introspection.contains("getDPIStages") {
                if let Ok((active, stages)) =
                    dpi.call::<_, _, (u8, Vec<(u16, u16)>)>("getDPIStages", &())
                {
                    for (i, (x, y)) in stages.iter().enumerate() {
                        s.dpi_stages.push(DpiStage {
                            x: *x as u32,
                            y: *y as u32,
                            color: STAGE_COLORS[i % 8],
                        });
                    }
                    s.active_stage = (active as usize).saturating_sub(1);
                }
            }
            if s.dpi_stages.is_empty() {
                let v: Vec<i32> = dpi.call("getDPI", &())?;
                s.dpi_stages.push(DpiStage {
                    x: *v.first().unwrap_or(&800) as u32,
                    y: *v.get(1).or(v.first()).unwrap_or(&800) as u32,
                    color: STAGE_COLORS[0],
                });
            }
        }
        if !self.caps.polling_rates.is_empty() {
            s.polling_hz = self
                .p("razer.device.misc")?
                .call::<_, _, i32>("getPollRate", &())
                .ok()
                .map(|v| v as u32);
        }
        if self.caps.sleep.is_some() {
            s.sleep_s = self
                .p("razer.device.power")?
                .call::<_, _, u16>("getIdleTime", &())
                .ok()
                .map(|v| v as u32);
        }
        s.battery = self.poll().ok().flatten();
        Ok(s)
    }
    fn apply(&mut self, st: &Setting) -> Result<()> {
        match st {
            Setting::Dpi { stage, x, y } => {
                let dpi = self.p("razer.device.dpi")?;
                if self.introspection.contains("setDPIStages") {
                    let (active, mut stages): (u8, Vec<(u16, u16)>) =
                        dpi.call("getDPIStages", &())?;
                    while stages.len() <= *stage {
                        stages.push((800, 800));
                    }
                    stages[*stage] = (*x as u16, *y as u16);
                    let _: () = dpi.call("setDPIStages", &(active, stages))?;
                }
                let _: () = dpi.call("setDPI", &(*x as u16, *y as u16))?;
            }
            Setting::ActiveStage(i) => {
                let dpi = self.p("razer.device.dpi")?;
                let (_, stages): (u8, Vec<(u16, u16)>) = dpi.call("getDPIStages", &())?;
                let _: () = dpi.call("setDPIStages", &((*i + 1) as u8, stages.clone()))?;
                if let Some((x, y)) = stages.get(*i) {
                    let _: () = dpi.call("setDPI", &(*x, *y))?;
                }
            }
            Setting::PollingRate(hz) => {
                let _: () = self
                    .p("razer.device.misc")?
                    .call("setPollRate", &(*hz as u16))?;
            }
            Setting::SleepTimer(s) => {
                let _: () = self
                    .p("razer.device.power")?
                    .call("setIdleTime", &((*s).clamp(60, 900) as u16))?;
            }
            Setting::StageCount(_) | Setting::StageColor { .. } => {}
            other => bail!(crate::tr!(
                "{} : non exposé par OpenRazer",
                "{}: not exposed by OpenRazer",
                other.describe()
            )),
        }
        Ok(())
    }
    fn poll(&mut self) -> Result<Option<Battery>> {
        if !self.caps.battery {
            return Ok(None);
        }
        let p = self.p("razer.device.power")?;
        let pct: f64 = p.call("getBattery", &())?;
        let charging: bool = p.call("isCharging", &()).unwrap_or(false);
        Ok(Some(Battery {
            percent: pct.round().clamp(0.0, 100.0) as u8,
            charging,
            voltage_mv: None,
        }))
    }
    fn is_alive(&mut self) -> bool {
        self.p("razer.device.misc")
            .and_then(|p| Ok(p.call::<_, _, String>("getDeviceName", &())?))
            .is_ok()
    }
}

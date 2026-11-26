//! libratbag bridge: talks to `ratbagd` over the system D-Bus (org.freedesktop.ratbag1),
//! which gives access to every device libratbag supports (Logitech, SteelSeries, Glorious,
//! Roccat, ASUS, …) with their onboard profiles and buttons. LEDs are never read or written:
//! lighting belongs to TuxRGB / OpenRGB. When ratbagd commits a profile it writes back the LED
//! values it read from the device, unchanged.

use crate::device::Device;
use crate::manager::ProbeContext;
use crate::model::*;
use anyhow::{anyhow, bail, Result};
use zbus::blocking::{Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, StructureBuilder, Value};

const DEST: &str = "org.freedesktop.ratbag1";
const IFACE: &str = "org.freedesktop.ratbag1.";

// libratbag `enum ratbag_button_action_special`
const SPECIAL: u32 = 1 << 30;
const SP_WHEEL_LEFT: u32 = SPECIAL + 2;
const SP_WHEEL_RIGHT: u32 = SPECIAL + 3;
const SP_WHEEL_UP: u32 = SPECIAL + 4;
const SP_WHEEL_DOWN: u32 = SPECIAL + 5;
const SP_RES_CYCLE_UP: u32 = SPECIAL + 7;
const SP_RES_UP: u32 = SPECIAL + 9;
const SP_RES_DOWN: u32 = SPECIAL + 10;
const SP_RES_ALTERNATE: u32 = SPECIAL + 11;
const SP_PROFILE_CYCLE_UP: u32 = SPECIAL + 13;

fn proxy<'a>(c: &Connection, path: &'a str, iface: &'a str) -> zbus::Result<Proxy<'a>> {
    zbus::blocking::proxy::Builder::<Proxy>::new(c)
        .destination(DEST)?
        .path(path)?
        .interface(iface)?
        .cache_properties(CacheProperties::No)
        .build()
}

fn iface(name: &str) -> String {
    format!("{IFACE}{name}")
}

fn prop<T>(c: &Connection, path: &str, i: &str, name: &str) -> Result<T>
where
    T: TryFrom<OwnedValue>,
    <T as TryFrom<OwnedValue>>::Error: Into<zbus::Error>,
{
    let ifn = iface(i);
    let p = proxy(c, path, &ifn)?;
    let v = p.get_property::<T>(name)?;
    Ok(v)
}

fn set<'t, T: Into<Value<'t>> + 't>(
    c: &Connection,
    path: &str,
    i: &str,
    name: &str,
    v: T,
) -> Result<()> {
    let ifn = iface(i);
    let p = proxy(c, path, &ifn)?;
    let r = p.set_property(name, v).map_err(|e| anyhow!("ratbagd: {e}"));
    r
}

pub struct RatbagDriver {
    conn: Option<Connection>,
    tried: bool,
}

impl RatbagDriver {
    pub fn new() -> Self {
        Self {
            conn: None,
            tried: false,
        }
    }
    pub fn available() -> bool {
        Connection::system()
            .ok()
            .and_then(|c| {
                proxy(
                    &c,
                    "/org/freedesktop/ratbag1",
                    "org.freedesktop.ratbag1.Manager",
                )
                .ok()?
                .get_property::<i32>("APIVersion")
                .ok()
            })
            .is_some()
    }
}

impl Default for RatbagDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl crate::device::Driver for RatbagDriver {
    fn id(&self) -> &'static str {
        "ratbag"
    }
    fn name(&self) -> &'static str {
        "libratbag (ratbagd)"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        if self.conn.is_none() && !self.tried {
            self.tried = true;
            self.conn = Connection::system().ok();
        }
        let Some(conn) = self.conn.clone() else {
            return vec![];
        };
        let Ok(paths) =
            prop::<Vec<OwnedObjectPath>>(&conn, "/org/freedesktop/ratbag1", "Manager", "Devices")
        else {
            return vec![];
        };
        let mut out: Vec<Box<dyn Device>> = Vec::new();
        for p in paths {
            let path = p.as_str().to_string();
            if ctx.is_taken_id(&format!("ratbag:{path}")) {
                continue;
            }
            let model: String = prop(&conn, &path, "Device", "Model").unwrap_or_default();
            // "usb:046d:c539:0"
            let parts: Vec<&str> = model.split(':').collect();
            let (vid, pid) = if parts.len() >= 3 {
                (
                    u16::from_str_radix(parts[1], 16).unwrap_or(0),
                    u16::from_str_radix(parts[2], 16).unwrap_or(0),
                )
            } else {
                (0, 0)
            };
            if ctx.is_claimed(vid, pid) {
                continue;
            }
            match RatbagDevice::new(
                conn.clone(),
                &path,
                vid,
                pid,
                parts.first().copied().unwrap_or("usb"),
            ) {
                Ok(d) => {
                    ctx.claim(vid, pid);
                    out.push(Box::new(d));
                }
                Err(e) => log::debug!("ratbag {path}: {e:#}"),
            }
        }
        out
    }
}

pub struct RatbagDevice {
    conn: Connection,
    path: String,
    info: DeviceInfo,
    caps: Capabilities,
    profiles: Vec<String>,
}

impl RatbagDevice {
    fn new(conn: Connection, path: &str, vid: u16, pid: u16, bus: &str) -> Result<Self> {
        let name: String = prop(&conn, path, "Device", "Name")?;
        let fw: String = prop(&conn, path, "Device", "FirmwareVersion").unwrap_or_default();
        let profiles: Vec<String> =
            prop::<Vec<OwnedObjectPath>>(&conn, path, "Device", "Profiles")?
                .into_iter()
                .map(|p| p.as_str().to_string())
                .collect();
        let mut d = Self {
            conn,
            path: path.to_string(),
            info: DeviceInfo {
                id: format!("ratbag:{path}"),
                name,
                vendor: crate::registry::vendor_name(vid),
                vid,
                pid,
                kind: DeviceKind::Mouse,
                connection: match bus {
                    "bluetooth" => Connection_::Bluetooth,
                    _ => Connection_::Usb,
                },
                driver: "libratbag (ratbagd)".into(),
                support: SupportLevel::Bridge,
                firmware: (!fw.is_empty()).then_some(fw),
                serial: None,
                path: None,
                notes: vec![crate::tr!(
                    "Géré via ratbagd : les modifications sont validées par Commit().",
                    "Handled by ratbagd: changes are validated with Commit()."
                )
                .into()],
            },
            caps: Capabilities::default(),
            profiles,
        };
        d.caps = d.build_caps()?;
        Ok(d)
    }

    fn active_profile(&self) -> Result<String> {
        for p in &self.profiles {
            if prop::<bool>(&self.conn, p, "Profile", "IsActive").unwrap_or(false) {
                return Ok(p.clone());
            }
        }
        self.profiles
            .first()
            .cloned()
            .ok_or_else(|| anyhow!(crate::tr!("aucun profil", "no profile")))
    }

    fn objs(&self, profile: &str, name: &str) -> Vec<String> {
        prop::<Vec<OwnedObjectPath>>(&self.conn, profile, "Profile", name)
            .map(|v| v.into_iter().map(|p| p.as_str().to_string()).collect())
            .unwrap_or_default()
    }

    fn build_caps(&self) -> Result<Capabilities> {
        let p = self.active_profile()?;
        let mut c = Capabilities::default();
        let res = self.objs(&p, "Resolutions");
        if let Some(r0) = res.first() {
            let list: Vec<u32> =
                prop(&self.conn, r0, "Resolution", "Resolutions").unwrap_or_default();
            let xy = prop::<OwnedValue>(&self.conn, r0, "Resolution", "Resolution")
                .map(|v| matches!(&*v, Value::Structure(_)))
                .unwrap_or(false);
            let min = list.iter().copied().min().unwrap_or(100);
            let max = list.iter().copied().max().unwrap_or(16000);
            let step = if list.len() > 1 {
                (list[1] - list[0]).max(1)
            } else {
                50
            };
            c.dpi = Some(DpiCaps {
                min,
                max,
                step,
                min_stages: res.len(),
                max_stages: res.len(),
                independent_xy: xy,
                stage_colors: false,
            });
        }
        c.polling_rates = prop(&self.conn, &p, "Profile", "ReportRates").unwrap_or_default();
        c.polling_rates.sort();
        let debounces: Vec<i32> = prop(&self.conn, &p, "Profile", "Debounces").unwrap_or_default();
        if !debounces.is_empty() {
            let v: Vec<u32> = debounces
                .iter()
                .filter(|x| **x >= 0)
                .map(|x| *x as u32)
                .collect();
            c.debounce = Some(RangeCaps::discrete(&v));
        }
        c.angle_snapping = prop::<i32>(&self.conn, &p, "Profile", "AngleSnapping")
            .map(|v| v >= 0)
            .unwrap_or(false);
        c.onboard_profiles = self.profiles.len() as u8;
        for (i, _) in self.objs(&p, "Buttons").iter().enumerate() {
            c.buttons.push(ButtonInfo {
                index: i as u8,
                name: crate::tr!("Bouton {}", "Button {}", i + 1),
            });
        }
        c.button_presets = vec![
            ButtonAction::Mouse(MouseButton::Left),
            ButtonAction::Mouse(MouseButton::Right),
            ButtonAction::Mouse(MouseButton::Middle),
            ButtonAction::Mouse(MouseButton::Back),
            ButtonAction::Mouse(MouseButton::Forward),
            ButtonAction::ScrollUp,
            ButtonAction::ScrollDown,
            ButtonAction::ScrollLeft,
            ButtonAction::ScrollRight,
            ButtonAction::DpiCycle,
            ButtonAction::DpiUp,
            ButtonAction::DpiDown,
            ButtonAction::DpiShift(400),
            ButtonAction::ProfileCycle,
            ButtonAction::Key {
                modifiers: 0,
                usage: 0x29,
            },
            ButtonAction::Disabled,
        ];
        Ok(c)
    }

    fn commit(&self) -> Result<()> {
        let ifn = iface("Device");
        let _: () = proxy(&self.conn, &self.path, &ifn)?.call("Commit", &())?;
        Ok(())
    }

    fn mapping_to_action(v: &OwnedValue) -> ButtonAction {
        let Value::Structure(s) = &**v else {
            return ButtonAction::Default;
        };
        let f = s.fields();
        let kind = match f.first() {
            Some(Value::U32(k)) => *k,
            _ => return ButtonAction::Default,
        };
        let inner = match f.get(1) {
            Some(Value::Value(b)) => b.as_ref().clone(),
            Some(x) => x.clone(),
            None => return ButtonAction::Default,
        };
        let u = match inner {
            Value::U32(u) => u,
            _ => 0,
        };
        match kind {
            0 => ButtonAction::Disabled,
            1 => match u {
                1 => ButtonAction::Mouse(MouseButton::Left),
                2 => ButtonAction::Mouse(MouseButton::Right),
                3 => ButtonAction::Mouse(MouseButton::Middle),
                4 => ButtonAction::Mouse(MouseButton::Back),
                5 => ButtonAction::Mouse(MouseButton::Forward),
                n => ButtonAction::Raw(vec![1, n as u8]),
            },
            2 => match u {
                SP_WHEEL_UP => ButtonAction::ScrollUp,
                SP_WHEEL_DOWN => ButtonAction::ScrollDown,
                SP_WHEEL_LEFT => ButtonAction::ScrollLeft,
                SP_WHEEL_RIGHT => ButtonAction::ScrollRight,
                SP_RES_CYCLE_UP => ButtonAction::DpiCycle,
                SP_RES_UP => ButtonAction::DpiUp,
                SP_RES_DOWN => ButtonAction::DpiDown,
                SP_RES_ALTERNATE => ButtonAction::DpiShift(400),
                SP_PROFILE_CYCLE_UP => ButtonAction::ProfileCycle,
                n => ButtonAction::Raw(vec![2, (n - SPECIAL) as u8]),
            },
            3 => ButtonAction::Raw(vec![3, u as u8]),
            4 => ButtonAction::Macro(0),
            _ => ButtonAction::Default,
        }
    }

    fn action_to_mapping(a: &ButtonAction) -> Result<(u32, u32)> {
        Ok(match a {
            ButtonAction::Disabled => (0, 0),
            ButtonAction::Mouse(MouseButton::Left) => (1, 1),
            ButtonAction::Mouse(MouseButton::Right) => (1, 2),
            ButtonAction::Mouse(MouseButton::Middle) => (1, 3),
            ButtonAction::Mouse(MouseButton::Back) => (1, 4),
            ButtonAction::Mouse(MouseButton::Forward) => (1, 5),
            ButtonAction::ScrollUp => (2, SP_WHEEL_UP),
            ButtonAction::ScrollDown => (2, SP_WHEEL_DOWN),
            ButtonAction::ScrollLeft => (2, SP_WHEEL_LEFT),
            ButtonAction::ScrollRight => (2, SP_WHEEL_RIGHT),
            ButtonAction::DpiCycle => (2, SP_RES_CYCLE_UP),
            ButtonAction::DpiUp => (2, SP_RES_UP),
            ButtonAction::DpiDown => (2, SP_RES_DOWN),
            ButtonAction::DpiShift(_) => (2, SP_RES_ALTERNATE),
            ButtonAction::ProfileCycle => (2, SP_PROFILE_CYCLE_UP),
            ButtonAction::Key { usage, .. } => (
                3,
                crate::keycodes::usage_to_evdev(*usage)
                    .ok_or_else(|| anyhow!(crate::tr!("touche inconnue", "unknown key")))?
                    as u32,
            ),
            other => bail!("{} : non pris en charge par ratbagd", other.label()),
        })
    }
}

use crate::model::Connection as Connection_;

impl Device for RatbagDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        let p = self.active_profile()?;
        let mut s = DeviceState {
            active_profile: self.profiles.iter().position(|x| *x == p).unwrap_or(0) as u8,
            ..Default::default()
        };
        for (i, r) in self.objs(&p, "Resolutions").iter().enumerate() {
            let v: OwnedValue = prop(&self.conn, r, "Resolution", "Resolution")?;
            let (x, y) = match &*v {
                Value::U32(u) => (*u, *u),
                Value::Structure(st) => match st.fields() {
                    [Value::U32(a), Value::U32(b)] => (*a, *b),
                    _ => (0, 0),
                },
                _ => (0, 0),
            };
            s.dpi_stages.push(DpiStage {
                x,
                y,
                color: STAGE_COLORS[i % 8],
            });
            if prop::<bool>(&self.conn, r, "Resolution", "IsActive").unwrap_or(false) {
                s.active_stage = i;
            }
        }
        s.polling_hz = prop::<u32>(&self.conn, &p, "Profile", "ReportRate").ok();
        s.debounce_ms = prop::<i32>(&self.conn, &p, "Profile", "Debounce")
            .ok()
            .filter(|v| *v >= 0)
            .map(|v| v as u32);
        s.angle_snapping = prop::<i32>(&self.conn, &p, "Profile", "AngleSnapping")
            .map(|v| v > 0)
            .unwrap_or(false);
        for b in self.objs(&p, "Buttons") {
            let m: OwnedValue = prop(&self.conn, &b, "Button", "Mapping")
                .unwrap_or_else(|_| OwnedValue::from(0u32));
            s.buttons.push(Self::mapping_to_action(&m));
        }
        Ok(s)
    }
    fn apply(&mut self, st: &Setting) -> Result<()> {
        let p = self.active_profile()?;
        match st {
            Setting::Dpi { stage, x, y } => {
                let r = self
                    .objs(&p, "Resolutions")
                    .get(*stage)
                    .cloned()
                    .ok_or_else(|| anyhow!(crate::tr!("palier inexistant", "no such stage")))?;
                if self
                    .caps
                    .dpi
                    .as_ref()
                    .map(|d| d.independent_xy)
                    .unwrap_or(false)
                {
                    let v = StructureBuilder::new()
                        .add_field(*x)
                        .add_field(*y)
                        .build()?;
                    set(
                        &self.conn,
                        &r,
                        "Resolution",
                        "Resolution",
                        Value::Structure(v),
                    )?;
                } else {
                    set(&self.conn, &r, "Resolution", "Resolution", *x)?;
                }
            }
            Setting::ActiveStage(i) => {
                let r = self
                    .objs(&p, "Resolutions")
                    .get(*i)
                    .cloned()
                    .ok_or_else(|| anyhow!(crate::tr!("palier inexistant", "no such stage")))?;
                let ifn = iface("Resolution");
                let _: () = proxy(&self.conn, &r, &ifn)?.call("SetActive", &())?;
            }
            Setting::PollingRate(hz) => set(&self.conn, &p, "Profile", "ReportRate", *hz)?,
            Setting::Debounce(ms) => set(&self.conn, &p, "Profile", "Debounce", *ms as i32)?,
            Setting::AngleSnapping(b) => {
                set(&self.conn, &p, "Profile", "AngleSnapping", *b as i32)?
            }
            Setting::ActiveProfile(i) => {
                let target =
                    self.profiles.get(*i as usize).cloned().ok_or_else(|| {
                        anyhow!(crate::tr!("profil inexistant", "no such profile"))
                    })?;
                let ifn = iface("Profile");
                let _: () = proxy(&self.conn, &target, &ifn)?.call("SetActive", &())?;
            }
            Setting::Button { index, action } => {
                let b = self
                    .objs(&p, "Buttons")
                    .get(*index as usize)
                    .cloned()
                    .ok_or_else(|| anyhow!(crate::tr!("bouton inexistant", "no such button")))?;
                let (kind, val) = Self::action_to_mapping(action)?;
                let v = StructureBuilder::new()
                    .add_field(kind)
                    .append_field(Value::Value(Box::new(Value::U32(val))))
                    .build()?;
                set(&self.conn, &b, "Button", "Mapping", Value::Structure(v))?;
            }
            Setting::StageCount(_) | Setting::StageColor { .. } => return Ok(()),
            other => bail!("{} : non pris en charge par ratbagd", other.describe()),
        }
        self.commit()
    }
    fn is_alive(&mut self) -> bool {
        prop::<String>(&self.conn, &self.path, "Device", "Name").is_ok()
    }
}

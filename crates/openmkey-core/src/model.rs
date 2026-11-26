//! Device-independent data model: identity, capabilities, state and changes.
//!
//! Drivers describe *what* a device can do through [`Capabilities`]; the UI
//! renders one card per capability and sends [`Setting`] values back.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Self::new((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
    pub fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Receiver,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Connection {
    Usb,
    Wireless,
    Bluetooth,
    Virtual,
    Unknown,
}

impl Connection {
    pub fn label(self) -> &'static str {
        match self {
            Connection::Usb => "USB",
            Connection::Wireless => "2.4 GHz",
            Connection::Bluetooth => "Bluetooth",
            Connection::Virtual => crate::tr!("Virtuel", "Virtual"),
            Connection::Unknown => "—",
        }
    }
}

/// How trustworthy the implementation behind a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SupportLevel {
    /// Native driver implemented from a public specification or a tested community protocol.
    Native,
    /// Handled through another open-source daemon (ratbagd, OpenRazer).
    Bridge,
    /// Reverse-engineered protocol, features not verified on every model.
    Experimental,
    /// Recognised but not configurable (raw HID console only).
    ReadOnly,
    /// Simulated device for discovery / testing.
    Demo,
}

impl SupportLevel {
    pub fn label(self) -> &'static str {
        match self {
            SupportLevel::Native => crate::tr!("Natif", "Native"),
            SupportLevel::Bridge => crate::tr!("Passerelle", "Bridge"),
            SupportLevel::Experimental => crate::tr!("Expérimental", "Experimental"),
            SupportLevel::ReadOnly => crate::tr!("Lecture seule", "Read-only"),
            SupportLevel::Demo => crate::tr!("Démo", "Demo"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Stable identifier, unique among connected devices.
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub vid: u16,
    pub pid: u16,
    pub kind: DeviceKind,
    pub connection: Connection,
    /// Human readable protocol / driver name.
    pub driver: String,
    pub support: SupportLevel,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub path: Option<String>,
    pub notes: Vec<String>,
}

impl DeviceInfo {
    pub fn vidpid(&self) -> String {
        format!("{:04x}:{:04x}", self.vid, self.pid)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DpiCaps {
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub min_stages: usize,
    pub max_stages: usize,
    pub independent_xy: bool,
    pub stage_colors: bool,
}

/// Lift-off distance in tenths of millimetres.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LodCaps {
    /// Discrete presets (e.g. `[10, 20]` = 1 mm / 2 mm).
    pub presets: Vec<u32>,
    /// Continuous range (min, max) in 0.1 mm steps when supported.
    pub fine: Option<(u32, u32)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RangeCaps {
    pub min: u32,
    pub max: u32,
    pub step: u32,
    /// If non-empty, only these values are valid.
    pub values: Vec<u32>,
}

impl RangeCaps {
    pub fn range(min: u32, max: u32, step: u32) -> Self {
        Self {
            min,
            max,
            step: step.max(1),
            values: vec![],
        }
    }
    pub fn discrete(values: &[u32]) -> Self {
        let min = values.iter().copied().min().unwrap_or(0);
        let max = values.iter().copied().max().unwrap_or(0);
        Self {
            min,
            max,
            step: 1,
            values: values.to_vec(),
        }
    }
    /// Snap an arbitrary value to the nearest valid one.
    pub fn snap(&self, v: u32) -> u32 {
        if !self.values.is_empty() {
            return *self
                .values
                .iter()
                .min_by_key(|x| (**x as i64 - v as i64).abs())
                .unwrap();
        }
        let v = v.clamp(self.min, self.max);
        let s = self.step.max(1);
        self.min + ((v - self.min + s / 2) / s) * s
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonInfo {
    pub index: u8,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MacroCaps {
    pub slots: u8,
    pub max_steps: u16,
    /// Stored in device memory (works without OpenMKey running).
    pub onboard: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct KeyboardCaps {
    pub layers: u8,
    pub rows: u8,
    pub cols: u8,
    pub encoders: u8,
    /// Actuation point range in hundredths of a millimetre (Hall-effect boards).
    pub actuation: Option<RangeCaps>,
    pub rapid_trigger: bool,
    pub macro_bytes: u16,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Capabilities {
    pub dpi: Option<DpiCaps>,
    pub polling_rates: Vec<u32>,
    pub lod: Option<LodCaps>,
    pub motion_sync: bool,
    pub ripple_control: bool,
    pub angle_snapping: bool,
    /// Sensor performance presets (e.g. "Standard", "Compétition", "Max / 20K FPS").
    pub sensor_modes: Vec<String>,
    pub surface_calibration: bool,
    pub long_range_mode: bool,
    pub debounce: Option<RangeCaps>,
    /// Sleep timer in seconds.
    pub sleep: Option<RangeCaps>,
    pub power_save: bool,
    pub battery: bool,
    pub buttons: Vec<ButtonInfo>,
    /// Actions this driver can write; empty = [`ButtonAction::presets`].
    pub button_presets: Vec<ButtonAction>,
    pub onboard_profiles: u8,
    pub macros: Option<MacroCaps>,
    /// Colour of the sensor LED under the mouse. Body / logo / zone lighting is never handled
    /// here: it belongs to TuxRGB (OpenRGB).
    pub sensor_led: bool,
    pub dongle_pairing: bool,
    pub factory_reset: bool,
    pub keyboard: Option<KeyboardCaps>,
    pub raw_hid: bool,
}

impl Capabilities {
    pub fn is_empty(&self) -> bool {
        self.dpi.is_none()
            && self.polling_rates.is_empty()
            && self.lod.is_none()
            && self.debounce.is_none()
            && self.sleep.is_none()
            && !self.battery
            && self.buttons.is_empty()
            && !self.sensor_led
            && self.keyboard.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DpiStage {
    pub x: u32,
    pub y: u32,
    pub color: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub voltage_mv: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl MouseButton {
    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => crate::tr!("Clic gauche", "Left click"),
            MouseButton::Right => crate::tr!("Clic droit", "Right click"),
            MouseButton::Middle => crate::tr!("Clic milieu", "Middle click"),
            MouseButton::Back => crate::tr!("Précédent", "Back"),
            MouseButton::Forward => crate::tr!("Suivant", "Forward"),
        }
    }
    pub fn mask(self) -> u8 {
        match self {
            MouseButton::Left => 0x01,
            MouseButton::Right => 0x02,
            MouseButton::Middle => 0x04,
            MouseButton::Back => 0x08,
            MouseButton::Forward => 0x10,
        }
    }
    pub fn from_mask(m: u8) -> Option<Self> {
        Some(match m {
            0x01 => MouseButton::Left,
            0x02 => MouseButton::Right,
            0x04 => MouseButton::Middle,
            0x08 => MouseButton::Back,
            0x10 => MouseButton::Forward,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonAction {
    /// Factory behaviour.
    Default,
    Disabled,
    Mouse(MouseButton),
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
    /// Keyboard key (HID usage) with modifier mask (bit0 LCtrl ... bit7 RGui).
    Key {
        modifiers: u8,
        usage: u8,
    },
    /// Consumer-page usage (media keys).
    Media(u16),
    DpiCycle,
    DpiUp,
    DpiDown,
    /// Temporarily switch to this DPI while held ("sniper").
    DpiShift(u32),
    ProfileCycle,
    Macro(u8),
    /// Driver-specific raw mapping we could read but not decode.
    Raw(Vec<u8>),
}

impl ButtonAction {
    pub fn label(&self) -> String {
        match self {
            ButtonAction::Default => crate::tr!("Par défaut", "Default").into(),
            ButtonAction::Disabled => crate::tr!("Désactivé", "Disabled").into(),
            ButtonAction::Mouse(b) => b.label().into(),
            ButtonAction::ScrollUp => crate::tr!("Molette ↑", "Wheel ↑").into(),
            ButtonAction::ScrollDown => crate::tr!("Molette ↓", "Wheel ↓").into(),
            ButtonAction::ScrollLeft => crate::tr!("Molette ←", "Wheel ←").into(),
            ButtonAction::ScrollRight => crate::tr!("Molette →", "Wheel →").into(),
            ButtonAction::Key { modifiers, usage } => {
                let mut s = crate::keycodes::modifiers_label(*modifiers);
                s.push_str(crate::keycodes::hid_usage_name(*usage));
                s
            }
            ButtonAction::Media(u) => crate::keycodes::consumer_name(*u).to_string(),
            ButtonAction::DpiCycle => crate::tr!("Cycle DPI", "DPI cycle").into(),
            ButtonAction::DpiUp => "DPI +".into(),
            ButtonAction::DpiDown => "DPI −".into(),
            ButtonAction::DpiShift(d) => format!("Sniper {d} DPI"),
            ButtonAction::ProfileCycle => crate::tr!("Profil suivant", "Next profile").into(),
            ButtonAction::Macro(i) => format!("Macro {}", i + 1),
            ButtonAction::Raw(b) => crate::tr!("Brut {}", "Raw {}", crate::hex(b)),
        }
    }

    /// Common choices offered in the remapping menu.
    pub fn presets() -> Vec<ButtonAction> {
        use ButtonAction::*;
        vec![
            Mouse(MouseButton::Left),
            Mouse(MouseButton::Right),
            Mouse(MouseButton::Middle),
            Mouse(MouseButton::Back),
            Mouse(MouseButton::Forward),
            ScrollUp,
            ScrollDown,
            DpiCycle,
            DpiUp,
            DpiDown,
            DpiShift(400),
            ProfileCycle,
            Media(0x00CD),
            Media(0x00E9),
            Media(0x00EA),
            Media(0x00E2),
            Media(0x00B5),
            Media(0x00B6),
            Key {
                modifiers: 0x01,
                usage: 0x06,
            },
            Key {
                modifiers: 0x01,
                usage: 0x19,
            },
            Key {
                modifiers: 0x00,
                usage: 0x29,
            },
            Disabled,
            Default,
        ]
    }
}

/// Physical key position for keyboard rendering (units of 1u key).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyPos {
    pub row: u8,
    pub col: u8,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyboardLayout {
    pub name: String,
    pub keys: Vec<KeyPos>,
    pub width: f32,
    pub height: f32,
}

impl KeyboardLayout {
    /// Plain grid fallback when no layout definition is available.
    pub fn grid(rows: u8, cols: u8) -> Self {
        let mut keys = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                keys.push(KeyPos {
                    row: r,
                    col: c,
                    x: c as f32,
                    y: r as f32,
                    w: 1.0,
                    h: 1.0,
                });
            }
        }
        Self {
            name: crate::trf!("Matrice {rows}×{cols}", "{rows}×{cols} matrix"),
            keys,
            width: cols as f32,
            height: rows as f32,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Keymap {
    pub rows: u8,
    pub cols: u8,
    /// layers[layer][row * cols + col] = keycode (QMK/VIA 16-bit).
    pub layers: Vec<Vec<u16>>,
}

impl Keymap {
    pub fn get(&self, layer: usize, row: u8, col: u8) -> Option<u16> {
        self.layers
            .get(layer)?
            .get(row as usize * self.cols as usize + col as usize)
            .copied()
    }
    pub fn set(&mut self, layer: usize, row: u8, col: u8, code: u16) {
        let cols = self.cols as usize;
        if let Some(l) = self.layers.get_mut(layer) {
            if let Some(k) = l.get_mut(row as usize * cols + col as usize) {
                *k = code;
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceState {
    pub dpi_stages: Vec<DpiStage>,
    pub active_stage: usize,
    pub polling_hz: Option<u32>,
    pub lod_tenths: Option<u32>,
    pub motion_sync: bool,
    pub ripple_control: bool,
    pub angle_snapping: bool,
    pub sensor_mode: usize,
    pub long_range: bool,
    pub debounce_ms: Option<u32>,
    pub sleep_s: Option<u32>,
    pub power_save: bool,
    pub battery: Option<Battery>,
    pub buttons: Vec<ButtonAction>,
    pub active_profile: u8,
    /// Sensor LED colour (under the mouse), when the device has one.
    pub sensor_led: Option<Rgb>,
    pub keymap: Option<Keymap>,
    pub layout: Option<KeyboardLayout>,
    pub macros: Vec<crate::macros::Macro>,
    /// Hundredths of a millimetre.
    pub actuation: Option<u32>,
    pub rapid_trigger: bool,
}

impl DeviceState {
    /// Express the configurable part of the state as a list of settings
    /// (used to save software profiles).
    pub fn to_settings(&self, caps: &Capabilities) -> Vec<Setting> {
        let mut v = Vec::new();
        if let Some(d) = &caps.dpi {
            v.push(Setting::StageCount(self.dpi_stages.len()));
            for (i, s) in self.dpi_stages.iter().enumerate() {
                v.push(Setting::Dpi {
                    stage: i,
                    x: s.x,
                    y: s.y,
                });
                if d.stage_colors {
                    v.push(Setting::StageColor {
                        stage: i,
                        color: s.color,
                    });
                }
            }
            v.push(Setting::ActiveStage(self.active_stage));
        }
        if let Some(hz) = self.polling_hz.filter(|_| !caps.polling_rates.is_empty()) {
            v.push(Setting::PollingRate(hz));
        }
        if let Some(l) = self.lod_tenths.filter(|_| caps.lod.is_some()) {
            v.push(Setting::LiftOff(l));
        }
        if caps.motion_sync {
            v.push(Setting::MotionSync(self.motion_sync));
        }
        if caps.ripple_control {
            v.push(Setting::RippleControl(self.ripple_control));
        }
        if caps.angle_snapping {
            v.push(Setting::AngleSnapping(self.angle_snapping));
        }
        if !caps.sensor_modes.is_empty() {
            v.push(Setting::SensorMode(self.sensor_mode));
        }
        if let Some(d) = self.debounce_ms.filter(|_| caps.debounce.is_some()) {
            v.push(Setting::Debounce(d));
        }
        if let Some(s) = self.sleep_s.filter(|_| caps.sleep.is_some()) {
            v.push(Setting::SleepTimer(s));
        }
        if caps.power_save {
            v.push(Setting::PowerSave(self.power_save));
        }
        for (i, b) in self.buttons.iter().enumerate() {
            if i < caps.buttons.len() {
                v.push(Setting::Button {
                    index: i as u8,
                    action: b.clone(),
                });
            }
        }
        if let Some(c) = self.sensor_led.filter(|_| caps.sensor_led) {
            v.push(Setting::SensorLed(c));
        }
        v
    }
}

/// A single change requested by the user or by a software profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Setting {
    Dpi {
        stage: usize,
        x: u32,
        y: u32,
    },
    StageColor {
        stage: usize,
        color: Rgb,
    },
    StageCount(usize),
    ActiveStage(usize),
    PollingRate(u32),
    LiftOff(u32),
    MotionSync(bool),
    RippleControl(bool),
    AngleSnapping(bool),
    SensorMode(usize),
    LongRange(bool),
    SurfaceCalibration,
    Debounce(u32),
    SleepTimer(u32),
    PowerSave(bool),
    Button {
        index: u8,
        action: ButtonAction,
    },
    ActiveProfile(u8),
    /// Sensor LED colour (under the mouse). The only LED OpenMKey ever writes besides the
    /// DPI stage colours.
    SensorLed(Rgb),
    Keycode {
        layer: u8,
        row: u8,
        col: u8,
        code: u16,
    },
    Macro {
        slot: u8,
        value: crate::macros::Macro,
    },
    Actuation(u32),
    RapidTrigger(bool),
    DonglePair,
    FactoryReset,
}

impl Setting {
    pub fn describe(&self) -> String {
        use crate::tr;
        match self {
            Setting::Dpi { stage, x, y } if x == y => {
                tr!("Palier {} → {} DPI", "Stage {} → {} DPI", stage + 1, x)
            }
            Setting::Dpi { stage, x, y } => tr!(
                "Palier {} → {}×{} DPI",
                "Stage {} → {}×{} DPI",
                stage + 1,
                x,
                y
            ),
            Setting::StageColor { stage, color } => {
                tr!(
                    "Couleur du palier {} → {}",
                    "Stage {} colour → {}",
                    stage + 1,
                    color.to_hex()
                )
            }
            Setting::StageCount(n) => tr!("{} paliers DPI", "{} DPI stages", n),
            Setting::ActiveStage(s) => tr!("Palier actif {}", "Active stage {}", s + 1),
            Setting::PollingRate(hz) => tr!("Fréquence {} Hz", "Polling rate {} Hz", hz),
            Setting::LiftOff(t) => format!("LOD {:.1} mm", *t as f32 / 10.0),
            Setting::MotionSync(b) => format!("Motion Sync {}", onoff(*b)),
            Setting::RippleControl(b) => format!("Ripple Control {}", onoff(*b)),
            Setting::AngleSnapping(b) => format!("Angle Snapping {}", onoff(*b)),
            Setting::SensorMode(m) => tr!("Mode capteur {}", "Sensor mode {}", m + 1),
            Setting::LongRange(b) => tr!("Longue portée {}", "Long range {}", onoff(*b)),
            Setting::SurfaceCalibration => {
                tr!("Calibration de surface", "Surface calibration").into()
            }
            Setting::Debounce(ms) => tr!("Anti-rebond {} ms", "Debounce {} ms", ms),
            Setting::SleepTimer(s) => tr!("Veille après {} s", "Sleep after {} s", s),
            Setting::PowerSave(b) => tr!("Économie d'énergie {}", "Power saving {}", onoff(*b)),
            Setting::Button { index, action } => tr!(
                "Bouton {} → {}",
                "Button {} → {}",
                index + 1,
                action.label()
            ),
            Setting::ActiveProfile(p) => tr!("Profil embarqué {}", "Onboard profile {}", p + 1),
            Setting::SensorLed(c) => tr!("LED du capteur → {}", "Sensor LED → {}", c.to_hex()),
            Setting::Keycode {
                layer,
                row,
                col,
                code,
            } => {
                tr!(
                    "Couche {} [{},{}] → {}",
                    "Layer {} [{},{}] → {}",
                    layer,
                    row,
                    col,
                    crate::keycodes::qmk_name(*code)
                )
            }
            Setting::Macro { slot, .. } => format!("Macro {}", slot + 1),
            Setting::Actuation(a) => tr!(
                "Actuation {:.2} mm",
                "Actuation {:.2} mm",
                *a as f32 / 100.0
            ),
            Setting::RapidTrigger(b) => format!("Rapid Trigger {}", onoff(*b)),
            Setting::DonglePair => tr!("Appairage du dongle", "Dongle pairing").into(),
            Setting::FactoryReset => tr!("Réinitialisation usine", "Factory reset").into(),
        }
    }

    /// Identity of the field this setting writes: two settings with the same key replace each
    /// other (used to coalesce slider moves and to build the undo history).
    pub fn key(&self) -> String {
        match self {
            Setting::Dpi { stage, .. } => format!("dpi{stage}"),
            Setting::StageColor { stage, .. } => format!("color{stage}"),
            Setting::Button { index, .. } => format!("button{index}"),
            Setting::Keycode {
                layer, row, col, ..
            } => format!("key{layer}.{row}.{col}"),
            Setting::Macro { slot, .. } => format!("macro{slot}"),
            other => {
                let d = format!("{other:?}");
                d.split(['(', ' ', '{']).next().unwrap_or("").to_string()
            }
        }
    }

    /// One-shot actions that cannot be undone or coalesced.
    pub fn is_action(&self) -> bool {
        matches!(
            self,
            Setting::SurfaceCalibration | Setting::DonglePair | Setting::FactoryReset
        )
    }

    /// Check a setting against what the device announced and normalise it (snap to the device's
    /// step). Anything outside the announced limits is refused before reaching the driver.
    pub fn validate(&self, caps: &Capabilities, state: &DeviceState) -> Result<Setting, String> {
        use crate::tr;
        let bad = |what: String| Err(what);
        Ok(match self {
            Setting::Dpi { stage, x, y } => {
                let Some(d) = &caps.dpi else {
                    return bad(tr!("pas de réglage DPI", "no DPI setting").into());
                };
                if *stage >= d.max_stages.max(1) {
                    return bad(tr!(
                        "palier {} hors limites",
                        "stage {} out of range",
                        stage + 1
                    ));
                }
                for v in [*x, *y] {
                    if v < d.min || v > d.max {
                        return bad(tr!(
                            "{} DPI hors des limites de l'appareil ({}–{})",
                            "{} DPI is outside the device limits ({}–{})",
                            v,
                            d.min,
                            d.max
                        ));
                    }
                }
                let r = RangeCaps::range(d.min, d.max, d.step);
                let x = r.snap(*x);
                let y = if d.independent_xy { r.snap(*y) } else { x };
                Setting::Dpi {
                    stage: *stage,
                    x,
                    y,
                }
            }
            Setting::StageColor { stage, color } => {
                let ok = caps
                    .dpi
                    .as_ref()
                    .is_some_and(|d| d.stage_colors && *stage < d.max_stages);
                if !ok {
                    return bad(tr!(
                        "couleur de palier non prise en charge",
                        "stage colour not supported"
                    )
                    .into());
                }
                Setting::StageColor {
                    stage: *stage,
                    color: *color,
                }
            }
            Setting::StageCount(n) => {
                let Some(d) = &caps.dpi else {
                    return bad(tr!("pas de réglage DPI", "no DPI setting").into());
                };
                if *n < d.min_stages.max(1) || *n > d.max_stages {
                    return bad(tr!(
                        "nombre de paliers invalide : {}",
                        "invalid stage count: {}",
                        n
                    ));
                }
                self.clone()
            }
            Setting::ActiveStage(i) => {
                let count = state.dpi_stages.len().max(1);
                if caps.dpi.is_none() || *i >= count {
                    return bad(tr!(
                        "palier {} inexistant",
                        "stage {} does not exist",
                        i + 1
                    ));
                }
                self.clone()
            }
            Setting::PollingRate(hz) => {
                if !caps.polling_rates.contains(hz) {
                    return bad(tr!(
                        "{} Hz non proposé par l'appareil",
                        "{} Hz is not offered by the device",
                        hz
                    ));
                }
                self.clone()
            }
            Setting::LiftOff(t) => {
                let Some(l) = &caps.lod else {
                    return bad("LOD".into());
                };
                let fine_ok = l.fine.is_some_and(|(a, b)| (a..=b).contains(t));
                if !l.presets.contains(t) && !fine_ok {
                    return bad(tr!(
                        "LOD {:.1} mm non proposé",
                        "LOD {:.1} mm not offered",
                        *t as f32 / 10.0
                    ));
                }
                self.clone()
            }
            Setting::MotionSync(_) if !caps.motion_sync => return bad("Motion Sync".into()),
            Setting::RippleControl(_) if !caps.ripple_control => {
                return bad("Ripple Control".into())
            }
            Setting::AngleSnapping(_) if !caps.angle_snapping => {
                return bad("Angle Snapping".into())
            }
            Setting::LongRange(_) if !caps.long_range_mode => return bad("Long range".into()),
            Setting::PowerSave(_) if !caps.power_save => return bad("Power save".into()),
            Setting::SurfaceCalibration if !caps.surface_calibration => {
                return bad("Calibration".into())
            }
            Setting::SensorMode(m) => {
                if *m >= caps.sensor_modes.len() {
                    return bad(tr!("mode capteur inconnu", "unknown sensor mode").into());
                }
                self.clone()
            }
            Setting::Debounce(ms) => {
                let Some(r) = &caps.debounce else {
                    return bad("debounce".into());
                };
                if *ms < r.min || *ms > r.max {
                    return bad(tr!(
                        "anti-rebond {} ms hors limites",
                        "debounce {} ms out of range",
                        ms
                    ));
                }
                Setting::Debounce(r.snap(*ms))
            }
            Setting::SleepTimer(s) => {
                let Some(r) = &caps.sleep else {
                    return bad("sleep".into());
                };
                if *s < r.min || *s > r.max {
                    return bad(tr!(
                        "veille {} s hors limites",
                        "sleep {} s out of range",
                        s
                    ));
                }
                Setting::SleepTimer(r.snap(*s))
            }
            Setting::Button { index, action } => {
                if *index as usize >= caps.buttons.len() {
                    return bad(tr!(
                        "bouton {} inexistant",
                        "button {} does not exist",
                        index + 1
                    ));
                }
                if !caps.button_presets.is_empty()
                    && !caps.button_presets.contains(action)
                    && !matches!(action, ButtonAction::Default | ButtonAction::Raw(_))
                {
                    return bad(tr!(
                        "action « {} » non prise en charge",
                        "action “{}” not supported",
                        action.label()
                    ));
                }
                self.clone()
            }
            Setting::ActiveProfile(p) => {
                if *p >= caps.onboard_profiles.max(1) {
                    return bad(tr!(
                        "profil {} inexistant",
                        "profile {} does not exist",
                        p + 1
                    ));
                }
                self.clone()
            }
            Setting::SensorLed(_) if !caps.sensor_led => {
                return bad(tr!("pas de LED de capteur", "no sensor LED").into());
            }
            Setting::Keycode {
                layer, row, col, ..
            } => {
                let Some(k) = &caps.keyboard else {
                    return bad("keymap".into());
                };
                if *layer >= k.layers || *row >= k.rows || *col >= k.cols {
                    return bad(tr!("touche hors de la matrice", "key outside the matrix").into());
                }
                self.clone()
            }
            Setting::Macro { slot, value } => {
                let Some(m) = &caps.macros else {
                    return bad("macros".into());
                };
                if *slot >= m.slots || value.steps.len() > m.max_steps as usize {
                    return bad(tr!(
                        "macro trop longue ou emplacement invalide",
                        "macro too long or invalid slot"
                    )
                    .into());
                }
                self.clone()
            }
            Setting::Actuation(a) => {
                let Some(r) = caps.keyboard.as_ref().and_then(|k| k.actuation.as_ref()) else {
                    return bad("actuation".into());
                };
                if *a < r.min || *a > r.max {
                    return bad(tr!("actuation hors limites", "actuation out of range").into());
                }
                Setting::Actuation(r.snap(*a))
            }
            Setting::RapidTrigger(_)
                if !caps.keyboard.as_ref().is_some_and(|k| k.rapid_trigger) =>
            {
                return bad("Rapid Trigger".into());
            }
            Setting::DonglePair if !caps.dongle_pairing => return bad("pairing".into()),
            Setting::FactoryReset if !caps.factory_reset => return bad("reset".into()),
            other => other.clone(),
        })
    }
}

impl DeviceState {
    /// The setting that would restore the current value of the field `s` writes
    /// (used for "undo" and for "restore the values from before").
    pub fn current_for(&self, s: &Setting) -> Option<Setting> {
        Some(match s {
            Setting::Dpi { stage, .. } => {
                let d = self.dpi_stages.get(*stage)?;
                Setting::Dpi {
                    stage: *stage,
                    x: d.x,
                    y: d.y,
                }
            }
            Setting::StageColor { stage, .. } => Setting::StageColor {
                stage: *stage,
                color: self.dpi_stages.get(*stage)?.color,
            },
            Setting::StageCount(_) => Setting::StageCount(self.dpi_stages.len()),
            Setting::ActiveStage(_) => Setting::ActiveStage(self.active_stage),
            Setting::PollingRate(_) => Setting::PollingRate(self.polling_hz?),
            Setting::LiftOff(_) => Setting::LiftOff(self.lod_tenths?),
            Setting::MotionSync(_) => Setting::MotionSync(self.motion_sync),
            Setting::RippleControl(_) => Setting::RippleControl(self.ripple_control),
            Setting::AngleSnapping(_) => Setting::AngleSnapping(self.angle_snapping),
            Setting::SensorMode(_) => Setting::SensorMode(self.sensor_mode),
            Setting::LongRange(_) => Setting::LongRange(self.long_range),
            Setting::Debounce(_) => Setting::Debounce(self.debounce_ms?),
            Setting::SleepTimer(_) => Setting::SleepTimer(self.sleep_s?),
            Setting::PowerSave(_) => Setting::PowerSave(self.power_save),
            Setting::Button { index, .. } => Setting::Button {
                index: *index,
                action: self.buttons.get(*index as usize)?.clone(),
            },
            Setting::ActiveProfile(_) => Setting::ActiveProfile(self.active_profile),
            Setting::SensorLed(_) => Setting::SensorLed(self.sensor_led?),
            Setting::Keycode {
                layer, row, col, ..
            } => Setting::Keycode {
                layer: *layer,
                row: *row,
                col: *col,
                code: self.keymap.as_ref()?.get(*layer as usize, *row, *col)?,
            },
            Setting::Macro { slot, .. } => Setting::Macro {
                slot: *slot,
                value: self.macros.get(*slot as usize)?.clone(),
            },
            Setting::Actuation(_) => Setting::Actuation(self.actuation?),
            Setting::RapidTrigger(_) => Setting::RapidTrigger(self.rapid_trigger),
            Setting::SurfaceCalibration | Setting::DonglePair | Setting::FactoryReset => {
                return None
            }
        })
    }

    /// Does this state (read back from the device) carry the value of `s`?
    /// `None` when the field cannot be read back.
    pub fn confirms(&self, s: &Setting) -> Option<bool> {
        if s.is_action() {
            return None;
        }
        let cur = self.current_for(s)?;
        Some(match (&cur, s) {
            // Devices that do not store button actions report Default for factory mappings.
            (
                Setting::Button {
                    action: ButtonAction::Default,
                    ..
                },
                _,
            ) => true,
            _ => cur == *s,
        })
    }

    /// Settings of `target` that differ from this state: only these are written when a
    /// profile is applied, so nothing else on the device is touched.
    pub fn diff(&self, target: &[Setting]) -> Vec<Setting> {
        target
            .iter()
            .filter(|s| self.current_for(s).as_ref() != Some(*s))
            .cloned()
            .collect()
    }
}

fn onoff(b: bool) -> &'static str {
    if b {
        crate::tr!("activé", "on")
    } else {
        crate::tr!("désactivé", "off")
    }
}

/// Default DPI indicator palette, used when a device does not store colours.
pub const STAGE_COLORS: [Rgb; 8] = [
    Rgb::new(0xFF, 0x3B, 0x30),
    Rgb::new(0xFF, 0x9F, 0x0A),
    Rgb::new(0xFF, 0xD6, 0x0A),
    Rgb::new(0x30, 0xD1, 0x58),
    Rgb::new(0x0A, 0x84, 0xFF),
    Rgb::new(0x5E, 0x5C, 0xE6),
    Rgb::new(0xBF, 0x5A, 0xF2),
    Rgb::new(0xFF, 0xFF, 0xFF),
];

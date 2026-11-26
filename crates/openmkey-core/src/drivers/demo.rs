//! Simulated devices exposing every capability — to explore the interface without hardware.

use crate::device::Device;
use crate::macros::{Macro, MacroStep, MacroTrigger};
use crate::manager::ProbeContext;
use crate::model::*;
use crate::tr;
use anyhow::Result;

pub struct DemoDriver;

impl crate::device::Driver for DemoDriver {
    fn id(&self) -> &'static str {
        "demo"
    }
    fn name(&self) -> &'static str {
        "Demo"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        if !ctx.options.demo {
            return vec![];
        }
        let mut v: Vec<Box<dyn Device>> = Vec::new();
        if !ctx.is_taken_id("demo:mouse") {
            v.push(Box::new(DemoMouse::new()));
        }
        if !ctx.is_taken_id("demo:keyboard") {
            v.push(Box::new(DemoKeyboard::new()));
        }
        v
    }
}

fn info(id: &str, name: &str, kind: DeviceKind, conn: Connection) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: name.into(),
        vendor: "OpenMKey".into(),
        vid: 0x1209,
        pid: if kind == DeviceKind::Mouse {
            0x4D01
        } else {
            0x4D02
        },
        kind,
        connection: conn,
        driver: "Simulation".into(),
        support: SupportLevel::Demo,
        firmware: Some("demo-1.0".into()),
        serial: None,
        path: None,
        notes: vec![tr!(
            "Périphérique simulé : aucune donnée n'est envoyée au matériel.",
            "Simulated device: nothing is sent to any hardware."
        )
        .into()],
    }
}

pub struct DemoMouse {
    info: DeviceInfo,
    caps: Capabilities,
    state: DeviceState,
    tick: u32,
}

impl DemoMouse {
    fn new() -> Self {
        let caps = Capabilities {
            dpi: Some(DpiCaps {
                min: 50,
                max: 30000,
                step: 50,
                min_stages: 1,
                max_stages: 8,
                independent_xy: true,
                stage_colors: true,
            }),
            polling_rates: vec![125, 250, 500, 1000, 2000, 4000, 8000],
            lod: Some(LodCaps {
                presets: vec![7, 10, 20],
                fine: Some((5, 30)),
            }),
            motion_sync: true,
            ripple_control: true,
            angle_snapping: true,
            sensor_modes: vec![
                tr!("Basique", "Basic").into(),
                tr!("Compétition", "Competition").into(),
                "Max · 20K FPS".into(),
            ],
            surface_calibration: true,
            long_range_mode: true,
            debounce: Some(RangeCaps::range(0, 30, 1)),
            sleep: Some(RangeCaps::range(10, 1800, 10)),
            power_save: true,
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
            button_presets: vec![],
            onboard_profiles: 4,
            macros: Some(MacroCaps {
                slots: 8,
                max_steps: 64,
                onboard: true,
            }),
            sensor_led: true,
            dongle_pairing: true,
            factory_reset: true,
            keyboard: None,
            raw_hid: false,
        };
        let dpis = [400, 800, 1600, 3200, 6400];
        let state = DeviceState {
            dpi_stages: dpis
                .iter()
                .enumerate()
                .map(|(i, d)| DpiStage {
                    x: *d,
                    y: *d,
                    color: STAGE_COLORS[i],
                })
                .collect(),
            active_stage: 1,
            polling_hz: Some(4000),
            lod_tenths: Some(10),
            motion_sync: true,
            ripple_control: false,
            angle_snapping: false,
            sensor_mode: 1,
            long_range: false,
            debounce_ms: Some(4),
            sleep_s: Some(60),
            power_save: false,
            battery: Some(Battery {
                percent: 82,
                charging: false,
                voltage_mv: Some(3990),
            }),
            buttons: vec![
                ButtonAction::Mouse(MouseButton::Left),
                ButtonAction::Mouse(MouseButton::Right),
                ButtonAction::Mouse(MouseButton::Middle),
                ButtonAction::Mouse(MouseButton::Back),
                ButtonAction::Mouse(MouseButton::Forward),
                ButtonAction::DpiCycle,
            ],
            active_profile: 0,
            sensor_led: Some(Rgb::new(0xFF, 0x3B, 0x30)),
            macros: vec![Macro {
                name: tr!("Copier-coller", "Copy & paste").into(),
                steps: vec![
                    MacroStep::KeyDown(0xE0),
                    MacroStep::KeyTap(0x06),
                    MacroStep::Delay(40),
                    MacroStep::KeyTap(0x19),
                    MacroStep::KeyUp(0xE0),
                ],
                trigger: MacroTrigger::Once,
            }],
            ..Default::default()
        };
        Self {
            info: info(
                "demo:mouse",
                tr!("Démo · Souris 8K PAW3950", "Demo · 8K PAW3950 mouse"),
                DeviceKind::Mouse,
                Connection::Wireless,
            ),
            caps,
            state,
            tick: 0,
        }
    }
}

fn apply_common(state: &mut DeviceState, st: &Setting) -> Result<()> {
    match st {
        Setting::Dpi { stage, x, y } => {
            if let Some(s) = state.dpi_stages.get_mut(*stage) {
                s.x = *x;
                s.y = *y;
            }
        }
        Setting::StageColor { stage, color } => {
            if let Some(s) = state.dpi_stages.get_mut(*stage) {
                s.color = *color;
            }
        }
        Setting::StageCount(n) => {
            let n = (*n).clamp(1, 8);
            while state.dpi_stages.len() < n {
                let i = state.dpi_stages.len();
                let last = state.dpi_stages.last().map(|s| s.x).unwrap_or(800);
                state.dpi_stages.push(DpiStage {
                    x: (last * 2).min(30000),
                    y: (last * 2).min(30000),
                    color: STAGE_COLORS[i % 8],
                });
            }
            state.dpi_stages.truncate(n);
            state.active_stage = state.active_stage.min(n - 1);
        }
        Setting::ActiveStage(i) => state.active_stage = *i,
        Setting::PollingRate(h) => state.polling_hz = Some(*h),
        Setting::LiftOff(t) => state.lod_tenths = Some(*t),
        Setting::MotionSync(b) => state.motion_sync = *b,
        Setting::RippleControl(b) => state.ripple_control = *b,
        Setting::AngleSnapping(b) => state.angle_snapping = *b,
        Setting::SensorMode(m) => state.sensor_mode = *m,
        Setting::LongRange(b) => state.long_range = *b,
        Setting::Debounce(d) => state.debounce_ms = Some(*d),
        Setting::SleepTimer(s) => state.sleep_s = Some(*s),
        Setting::PowerSave(b) => state.power_save = *b,
        Setting::Button { index, action } => {
            if let Some(b) = state.buttons.get_mut(*index as usize) {
                *b = action.clone();
            }
        }
        Setting::ActiveProfile(p) => state.active_profile = *p,
        Setting::SensorLed(c) => state.sensor_led = Some(*c),
        Setting::Macro { slot, value } => {
            while state.macros.len() <= *slot as usize {
                state.macros.push(Macro {
                    name: format!("Macro {}", state.macros.len() + 1),
                    ..Default::default()
                });
            }
            state.macros[*slot as usize] = value.clone();
        }
        Setting::Keycode {
            layer,
            row,
            col,
            code,
        } => {
            if let Some(k) = state.keymap.as_mut() {
                k.set(*layer as usize, *row, *col, *code);
            }
        }
        Setting::Actuation(a) => state.actuation = Some(*a),
        Setting::RapidTrigger(b) => state.rapid_trigger = *b,
        Setting::SurfaceCalibration | Setting::DonglePair | Setting::FactoryReset => {
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
    }
    Ok(())
}

impl Device for DemoMouse {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        Ok(self.state.clone())
    }
    fn apply(&mut self, st: &Setting) -> Result<()> {
        apply_common(&mut self.state, st)
    }
    fn poll(&mut self) -> Result<Option<Battery>> {
        self.tick += 1;
        if let Some(b) = self.state.battery.as_mut() {
            if self.tick.is_multiple_of(40) && b.percent > 5 {
                b.percent -= 1;
            }
        }
        Ok(self.state.battery)
    }
}

pub struct DemoKeyboard {
    info: DeviceInfo,
    caps: Capabilities,
    state: DeviceState,
}

/// 75 % layout (16 columns × 6 rows matrix).
pub fn layout_75() -> (KeyboardLayout, Vec<u16>) {
    let rows: Vec<Vec<(f32, u16)>> = vec![
        // (width, keycode)
        [(1.0, 0x29)]
            .into_iter()
            .chain((0x3A..=0x45).map(|k| (1.0, k)))
            .chain([(1.0, 0x4C), (1.0, 0x46)])
            .collect(),
        [(1.0, 0x35)]
            .into_iter()
            .chain((0x1E..=0x27).map(|k| (1.0, k)))
            .chain([(1.0, 0x2D), (1.0, 0x2E), (2.0, 0x2A), (1.0, 0x4B)])
            .collect(),
        [(1.5, 0x2B)]
            .into_iter()
            .chain([0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13].map(|k| (1.0, k)))
            .chain([(1.0, 0x2F), (1.0, 0x30), (1.5, 0x31), (1.0, 0x4E)])
            .collect(),
        [(1.75, 0x39)]
            .into_iter()
            .chain(
                [
                    0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34,
                ]
                .map(|k| (1.0, k)),
            )
            .chain([(2.25, 0x28), (1.0, 0x4A)])
            .collect(),
        [(2.25, 0xE1)]
            .into_iter()
            .chain([0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38].map(|k| (1.0, k)))
            .chain([(1.75, 0xE5), (1.0, 0x52)])
            .collect(),
        vec![
            (1.25, 0xE0),
            (1.25, 0xE3),
            (1.25, 0xE2),
            (6.25, 0x2C),
            (1.0, 0xE6),
            (1.0, crate::keycodes::QK_MOMENTARY | 1),
            (1.0, 0xE4),
            (1.0, 0x50),
            (1.0, 0x51),
            (1.0, 0x4F),
        ],
    ];
    let cols = 16u8;
    let mut keys = Vec::new();
    let mut codes = vec![0u16; 6 * cols as usize];
    let mut maxx = 0f32;
    for (r, row) in rows.iter().enumerate() {
        let mut x = 0f32;
        let y = r as f32 + if r > 0 { 0.25 } else { 0.0 };
        for (c, (w, code)) in row.iter().enumerate() {
            if r == 0 && c == 13 {
                x += 0.25;
            }
            if r == 5 && c == 7 {
                x += 0.25;
            }
            keys.push(KeyPos {
                row: r as u8,
                col: c as u8,
                x,
                y,
                w: *w,
                h: 1.0,
            });
            codes[r * cols as usize + c] = *code;
            x += w;
        }
        maxx = maxx.max(x);
    }
    (
        KeyboardLayout {
            name: "75 %".into(),
            keys,
            width: maxx,
            height: 6.25,
        },
        codes,
    )
}

impl DemoKeyboard {
    fn new() -> Self {
        let (layout, base) = layout_75();
        let mut fn_layer = vec![0x0001u16; base.len()];
        for (i, k) in [0xAE, 0xAC, 0xAB, 0xA8, 0xAA, 0xA9].iter().enumerate() {
            fn_layer[1 + i] = *k;
        }
        fn_layer[16 * 2 + 1] = 0x7820;
        fn_layer[16 * 2 + 2] = 0x7821;
        let layers = vec![base, fn_layer, vec![0x0001; 96], vec![0x0001; 96]];
        let caps = Capabilities {
            polling_rates: vec![125, 250, 500, 1000, 2000, 4000, 8000],
            debounce: Some(RangeCaps::range(0, 20, 1)),
            keyboard: Some(KeyboardCaps {
                layers: 4,
                rows: 6,
                cols: 16,
                encoders: 1,
                actuation: Some(RangeCaps::range(10, 400, 5)),
                rapid_trigger: true,
                macro_bytes: 1024,
            }),
            macros: Some(MacroCaps {
                slots: 16,
                max_steps: 200,
                onboard: true,
            }),
            factory_reset: true,
            ..Default::default()
        };
        let state = DeviceState {
            polling_hz: Some(8000),
            debounce_ms: Some(1),
            keymap: Some(Keymap {
                rows: 6,
                cols: 16,
                layers,
            }),
            layout: Some(layout),
            actuation: Some(120),
            rapid_trigger: true,
            ..Default::default()
        };
        Self {
            info: info(
                "demo:keyboard",
                tr!(
                    "Démo · Clavier 75 % Hall Effect",
                    "Demo · 75% Hall Effect keyboard"
                ),
                DeviceKind::Keyboard,
                Connection::Usb,
            ),
            caps,
            state,
        }
    }
}

impl Device for DemoKeyboard {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        Ok(self.state.clone())
    }
    fn apply(&mut self, st: &Setting) -> Result<()> {
        apply_common(&mut self.state, st)
    }
}

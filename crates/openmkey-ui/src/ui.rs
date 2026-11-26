//! Glue between the Slint `App` global and the I/O worker.

use crate::system;
use crate::theme;
use crate::tray::{OpenMKeyTray, TrayDevice};
use crate::update::{self as upd, Check, Release};
use crate::worker::{Cmd, Event, Summary};
use crate::*;
use openmkey_core::device::RawKind;
use openmkey_core::keycodes;
use openmkey_core::macros::{Macro, MacroStep};
use openmkey_core::profiles::{Config, SoftwareProfile};
use openmkey_core::udev::{self, UdevOptions};
use openmkey_core::*;
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct UiModel {
    devices: Vec<Summary>,
    info: Option<DeviceInfo>,
    caps: Capabilities,
    state: DeviceState,
    layer: usize,
    sel: Option<(u8, u8)>,
    group: usize,
    macro_idx: usize,
    recording: Option<Instant>,
    last_event: Option<Instant>,
    held: HashSet<u8>,
    toast_token: i32,
}

pub struct Ctx {
    ui: slint::Weak<AppWindow>,
    tx: Sender<Cmd>,
    rx: Receiver<Event>,
    m: RefCell<UiModel>,
    config: Arc<Mutex<Config>>,
    log: Rc<VecModel<LogLine>>,
    tray: RefCell<Option<ksni::blocking::Handle<OpenMKeyTray>>>,
    release: RefCell<Option<Release>>,
    installed: RefCell<Option<std::path::PathBuf>>,
    update_timer: slint::Timer,
}

thread_local! {
    static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
}

/// Called from the worker thread after sending events.
pub fn notify() {
    let _ = slint::invoke_from_event_loop(|| {
        let ctx = CTX.with(|c| c.borrow().clone());
        if let Some(ctx) = ctx {
            ctx.drain();
        }
    });
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}
fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}
fn col(c: Rgb) -> Color {
    Color::from_rgb_u8(c.r, c.g, c.b)
}
fn rgb(c: Color) -> Rgb {
    Rgb::new(c.red(), c.green(), c.blue())
}

const MACRO_KEYS: &[u8] = &[
    0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x13,
    0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23,
    0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x4F, 0x50, 0x51, 0x52, 0x3A, 0x3B, 0x3C,
    0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0xE0, 0xE1, 0xE2, 0xE3,
];

fn key_char_table() -> Vec<(char, u8)> {
    use slint::platform::Key;
    let mut v: Vec<(char, u8)> = vec![
        (Key::Shift.into(), 0xE1),
        (Key::ShiftR.into(), 0xE5),
        (Key::Control.into(), 0xE0),
        (Key::ControlR.into(), 0xE4),
        (Key::Alt.into(), 0xE2),
        (Key::AltGr.into(), 0xE6),
        (Key::Meta.into(), 0xE3),
        (Key::MetaR.into(), 0xE7),
        (Key::Return.into(), 0x28),
        (Key::Escape.into(), 0x29),
        (Key::Backspace.into(), 0x2A),
        (Key::Tab.into(), 0x2B),
        (Key::Space.into(), 0x2C),
        (Key::CapsLock.into(), 0x39),
        (Key::Insert.into(), 0x49),
        (Key::Home.into(), 0x4A),
        (Key::PageUp.into(), 0x4B),
        (Key::Delete.into(), 0x4C),
        (Key::End.into(), 0x4D),
        (Key::PageDown.into(), 0x4E),
        (Key::RightArrow.into(), 0x4F),
        (Key::LeftArrow.into(), 0x50),
        (Key::DownArrow.into(), 0x51),
        (Key::UpArrow.into(), 0x52),
    ];
    let f = [
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
    ];
    for (i, k) in f.into_iter().enumerate() {
        v.push((k.into(), 0x3A + i as u8));
    }
    v
}

fn text_to_usage(t: &str) -> Option<u8> {
    let c = t.chars().next()?;
    if let Some((_, u)) = key_char_table().into_iter().find(|(k, _)| *k == c) {
        return Some(u);
    }
    keycodes::char_to_usage(c.to_ascii_lowercase()).map(|(u, _)| u)
}

fn macro_step_ui(s: &MacroStep) -> MacroStepUi {
    let (kind, value) = match s {
        MacroStep::KeyDown(k) => (0, *k as i32),
        MacroStep::KeyUp(k) => (1, *k as i32),
        MacroStep::KeyTap(k) => (2, *k as i32),
        MacroStep::MouseDown(_) => (3, 0),
        MacroStep::MouseUp(_) => (4, 0),
        MacroStep::MouseClick(_) => (5, 0),
        MacroStep::Delay(ms) => (6, *ms as i32),
        MacroStep::LoopStart(n) => (7, *n as i32),
        MacroStep::LoopEnd => (8, 0),
    };
    MacroStepUi {
        kind,
        label: ss(s.label()),
        value,
    }
}

fn mouse_btn(i: i32) -> MouseButton {
    [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
        MouseButton::Forward,
    ][i.clamp(0, 4) as usize]
}

fn hz_label(hz: u32) -> String {
    if hz >= 1000 {
        format!("{}K", hz as f32 / 1000.0)
    } else {
        hz.to_string()
    }
}

pub fn format_sleep(s: i32) -> String {
    let s = s.max(0);
    match (s / 60, s % 60) {
        (0, sec) => format!("{sec} s"),
        (m, 0) => format!("{m} min"),
        (m, sec) => format!("{m} min {sec} s"),
    }
}

fn caps_ui(c: &Capabilities) -> Caps {
    let d = c.dpi.clone().unwrap_or_default();
    let lod = c.lod.clone().unwrap_or_default();
    let deb = c.debounce.clone().unwrap_or_default();
    let sl = c.sleep.clone().unwrap_or_default();
    let kb = c.keyboard.clone().unwrap_or_default();
    let act = kb.actuation.clone().unwrap_or_default();
    Caps {
        has_dpi: c.dpi.is_some(),
        dpi_min: d.min as i32,
        dpi_max: d.max as i32,
        dpi_step: d.step.max(1) as i32,
        dpi_max_stages: d.max_stages as i32,
        dpi_min_stages: d.min_stages as i32,
        dpi_xy: d.independent_xy,
        dpi_colors: d.stage_colors,
        polling: model(c.polling_rates.iter().map(|v| *v as i32).collect()),
        polling_labels: model(c.polling_rates.iter().map(|v| ss(hz_label(*v))).collect()),
        has_lod: c.lod.is_some(),
        lod_presets: model(lod.presets.iter().map(|v| *v as i32).collect()),
        lod_labels: model(
            lod.presets
                .iter()
                .map(|v| ss(format!("{} mm", *v as f32 / 10.0)))
                .collect(),
        ),
        lod_fine: lod.fine.is_some(),
        lod_min: lod.fine.map(|f| f.0 as i32).unwrap_or(0),
        lod_max: lod.fine.map(|f| f.1 as i32).unwrap_or(0),
        motion_sync: c.motion_sync,
        ripple: c.ripple_control,
        angle: c.angle_snapping,
        sensor_modes: model(c.sensor_modes.iter().map(ss).collect()),
        calibration: c.surface_calibration,
        long_range: c.long_range_mode,
        has_debounce: c.debounce.is_some(),
        debounce_min: deb.min as i32,
        debounce_max: deb.max as i32,
        debounce_step: deb.step.max(1) as i32,
        debounce_values: model(deb.values.iter().map(|v| *v as i32).collect()),
        debounce_labels: model(deb.values.iter().map(|v| ss(format!("{v} ms"))).collect()),
        has_sleep: c.sleep.is_some(),
        sleep_min: sl.min as i32,
        sleep_max: sl.max as i32,
        sleep_step: sl.step.max(1) as i32,
        power_save: c.power_save,
        battery: c.battery,
        buttons: !c.buttons.is_empty(),
        onboard_profiles: c.onboard_profiles as i32,
        macros: c
            .macros
            .as_ref()
            .map(|m| m.onboard && m.slots > 0)
            .unwrap_or(false),
        macro_slots: c.macros.as_ref().map(|m| m.slots as i32).unwrap_or(0),
        sensor_led: c.sensor_led,
        pairing: c.dongle_pairing,
        factory_reset: c.factory_reset,
        keyboard: c.keyboard.is_some(),
        layers: kb.layers as i32,
        actuation: kb.actuation.is_some(),
        act_min: act.min as i32,
        act_max: act.max as i32,
        rapid_trigger: kb.rapid_trigger,
        raw: c.raw_hid,
        empty: c.is_empty(),
    }
}

fn state_ui(c: &Capabilities, s: &DeviceState) -> StateUi {
    let colors = c.dpi.as_ref().map(|d| d.stage_colors).unwrap_or(false);
    let pos = |list: &[u32], v: Option<u32>| {
        v.and_then(|v| list.iter().position(|x| *x == v))
            .map(|p| p as i32)
            .unwrap_or(-1)
    };
    StateUi {
        stages: model(
            s.dpi_stages
                .iter()
                .enumerate()
                .map(|(i, d)| DpiStageUi {
                    x: d.x as i32,
                    y: d.y as i32,
                    color: col(if colors { d.color } else { STAGE_COLORS[i % 8] }),
                })
                .collect(),
        ),
        active_stage: s.active_stage as i32,
        polling: s.polling_hz.unwrap_or(0) as i32,
        polling_index: pos(&c.polling_rates, s.polling_hz),
        lod: s.lod_tenths.unwrap_or(10) as i32,
        lod_index: pos(&c.lod.clone().unwrap_or_default().presets, s.lod_tenths),
        motion_sync: s.motion_sync,
        ripple: s.ripple_control,
        angle: s.angle_snapping,
        sensor_mode: s.sensor_mode as i32,
        long_range: s.long_range,
        debounce: s.debounce_ms.unwrap_or(0) as i32,
        debounce_index: pos(
            &c.debounce.clone().unwrap_or_default().values,
            s.debounce_ms,
        ),
        sleep: s.sleep_s.unwrap_or(0) as i32,
        power_save: s.power_save,
        battery: s.battery.map(|b| b.percent as i32).unwrap_or(-1),
        charging: s.battery.map(|b| b.charging).unwrap_or(false),
        voltage: s
            .battery
            .and_then(|b| b.voltage_mv)
            .map(|v| v as i32)
            .unwrap_or(0),
        profile: s.active_profile as i32,
        actuation: s.actuation.unwrap_or(0) as i32,
        rapid_trigger: s.rapid_trigger,
        sensor_led: col(s.sensor_led.unwrap_or(Rgb::new(0xFF, 0x3B, 0x30))),
    }
}

fn info_ui(i: &DeviceInfo) -> InfoUi {
    InfoUi {
        name: ss(&i.name),
        vendor: ss(i.vendor.to_uppercase()),
        vidpid: ss(i.vidpid()),
        driver: ss(&i.driver),
        support: ss(i.support.label()),
        level: level(i.support),
        connection: ss(i.connection.label()),
        firmware: ss(i.firmware.clone().unwrap_or_default()),
        serial: ss(i.serial.clone().unwrap_or_default()),
        path: ss(i
            .path
            .clone()
            .unwrap_or_else(|| tr!("D-Bus / virtuel", "D-Bus / virtual").into())),
        kind: kind(i.kind),
        notes: model(i.notes.iter().map(ss).collect()),
    }
}

fn level(s: SupportLevel) -> i32 {
    match s {
        SupportLevel::Native => 0,
        SupportLevel::Bridge => 1,
        SupportLevel::Experimental => 2,
        SupportLevel::ReadOnly => 3,
        SupportLevel::Demo => 4,
    }
}
fn kind(k: DeviceKind) -> i32 {
    match k {
        DeviceKind::Mouse => 0,
        DeviceKind::Keyboard => 1,
        DeviceKind::Receiver => 2,
        DeviceKind::Other => 3,
    }
}

fn presets(c: &Capabilities) -> Vec<ButtonAction> {
    if c.button_presets.is_empty() {
        ButtonAction::presets()
    } else {
        c.button_presets.clone()
    }
}

/// Short keycap legend.
fn keycap(code: u16) -> String {
    let short = match code {
        0x29 => tr!("Échap", "Esc"),
        0x2A => "⌫",
        0x28 => tr!("Entrée", "Enter"),
        0x2B => "Tab ⇥",
        0x39 => tr!("Verr Maj", "Caps"),
        0x46 => tr!("Impr", "PrtSc"),
        0x49 => tr!("Inser", "Ins"),
        0x4A => tr!("Début", "Home"),
        0x4C => tr!("Suppr", "Del"),
        0x4D => tr!("Fin", "End"),
        0xE0 => "Ctrl",
        0xE1 => tr!("⇧ Maj", "⇧ Shift"),
        0xE2 => "Alt",
        0xE3 => "Super",
        0xE4 => "Ctrl",
        0xE5 => tr!("⇧ Maj", "⇧ Shift"),
        0xE6 => "AltGr",
        0xE7 => "Super",
        0x2C => "",
        _ => "",
    };
    if !short.is_empty() || code == 0x2C {
        return short.to_string();
    }
    keycodes::qmk_name(code)
}

fn key_kind(code: u16) -> i32 {
    match code {
        0x0000 | 0x0001 => 3,
        0xE0..=0xE7 | 0x0100..=0x3FFF => 1,
        0x00A5..=0x00DA | 0x4000..=0x7FFF => 2,
        _ => 0,
    }
}

impl Ctx {
    fn ui(&self) -> AppWindow {
        self.ui.upgrade().expect("window alive")
    }
    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    pub fn toast(&self, msg: impl Into<String>, err: bool) {
        self.show_toast(msg.into(), err, false);
    }

    /// Confirmation of a change, with an "Undo" action when the previous value is known.
    fn toast_with_undo(&self, msg: String, undo: bool) {
        self.show_toast(msg, false, undo);
    }

    fn show_toast(&self, msg: String, err: bool, undo: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        let app = ui.global::<App>();
        app.set_toast_undo(undo);
        let token = {
            let mut m = self.m.borrow_mut();
            m.toast_token += 1;
            m.toast_token
        };
        app.set_toast(ss(msg));
        app.set_toast_error(err);
        app.set_toast_token(token);
        app.set_toast_visible(true);
        let weak = self.ui.clone();
        slint::Timer::single_shot(
            Duration::from_millis(if err {
                6500
            } else if undo {
                6000
            } else {
                3800
            }),
            move || {
                if let Some(ui) = weak.upgrade() {
                    let app = ui.global::<App>();
                    if app.get_toast_token() == token {
                        app.set_toast_visible(false);
                    }
                }
            },
        );
    }

    fn drain(&self) {
        while let Ok(ev) = self.rx.try_recv() {
            self.on_event(ev);
        }
    }

    fn on_event(&self, ev: Event) {
        let ui = self.ui();
        let app = ui.global::<App>();
        match ev {
            Event::Devices(list) => {
                // Optional start-up selection (used for documentation screenshots).
                if let Ok(want) = std::env::var("OPENMKEY_START_DEVICE") {
                    if self.m.borrow().devices.is_empty() {
                        if let Some(d) = list
                            .iter()
                            .find(|d| d.info.name.to_lowercase().contains(&want.to_lowercase()))
                        {
                            self.send(Cmd::Select(d.info.id.clone()));
                        }
                    }
                }
                self.m.borrow_mut().devices = list;
                self.push_devices();
            }
            Event::Selected(Some(sel)) => {
                let (info, caps, state) = *sel;
                {
                    let mut m = self.m.borrow_mut();
                    m.info = Some(info.clone());
                    m.caps = caps;
                    m.state = state;
                    m.layer = 0;
                    m.sel = None;
                }
                app.set_current_id(ss(&info.id));
                self.push_all();
                app.set_reveal_token(app.get_reveal_token() + 1);
                self.push_devices();
            }
            Event::Selected(None) => {
                {
                    let mut m = self.m.borrow_mut();
                    m.info = None;
                    m.caps = Capabilities::default();
                    m.state = DeviceState::default();
                }
                app.set_current_id(SharedString::new());
                self.push_all();
                app.set_reveal_token(app.get_reveal_token() + 1);
            }
            Event::State(s) => {
                self.m.borrow_mut().state = s;
                self.push_all();
            }
            Event::Battery(id, b) => {
                {
                    let mut m = self.m.borrow_mut();
                    if let Some(d) = m.devices.iter_mut().find(|d| d.info.id == id) {
                        d.battery = b;
                    }
                    if m.info.as_ref().map(|i| i.id == id).unwrap_or(false) {
                        m.state.battery = b;
                    }
                }
                self.push_devices();
                self.push_state();
            }
            Event::Toast(msg, err) => self.toast(msg, err),
            Event::Applied { desc, undo } => self.toast_with_undo(desc, undo),
            Event::Conflicts(list) => app.set_conflicts(ss(list.join(", "))),
            Event::Busy(b) => app.set_busy(b),
            Event::Log(lines) => {
                for (t, d) in lines {
                    self.log.push(LogLine {
                        text: ss(t),
                        dir: d,
                    });
                }
                while self.log.row_count() > 600 {
                    self.log.remove(0);
                }
            }
            Event::Loaded {
                udev_denied,
                ratbag,
                openrazer,
            } => {
                app.set_loaded(true);
                app.set_udev_denied(udev_denied as i32);
                app.set_udev_installed(udev::installed().is_some());
                app.set_udev_current(udev::is_current(self.udev_opts()));
                app.set_ratbag_available(ratbag);
                app.set_openrazer_available(openrazer);
            }
            Event::Focus { app: a, profile } => {
                app.set_focused_app(ss(a));
                app.set_active_sw_profile(ss(&profile));
                if let Some(t) = self.tray.borrow().as_ref() {
                    t.update(|t| t.profile = profile);
                }
            }
            Event::MacroDone => app.set_macro_playing(false),
            Event::UdevInstalled(ok) => {
                app.set_udev_done(ok);
                app.set_udev_installed(udev::installed().is_some());
                app.set_udev_current(udev::is_current(self.udev_opts()));
            }
        }
    }

    fn push_devices(&self) {
        let ui = self.ui();
        let app = ui.global::<App>();
        let m = self.m.borrow();
        let items: Vec<DeviceItem> = m
            .devices
            .iter()
            .map(|s| DeviceItem {
                id: ss(&s.info.id),
                name: ss(&s.info.name),
                subtitle: ss(format!(
                    "{} · {}{}",
                    s.info.support.label(),
                    s.info.connection.label(),
                    if s.empty {
                        tr!(" · non configurable", " · not configurable")
                    } else {
                        ""
                    }
                )),
                kind: kind(s.info.kind),
                battery: s.battery.map(|b| b.percent as i32).unwrap_or(-1),
                charging: s.battery.map(|b| b.charging).unwrap_or(false),
                support: ss(s.info.support.label()),
                level: level(s.info.support),
            })
            .collect();
        app.set_devices(model(items));
        let td: Vec<TrayDevice> = m
            .devices
            .iter()
            .filter(|d| d.info.support != SupportLevel::ReadOnly)
            .map(|d| TrayDevice {
                name: d.info.name.clone(),
                battery: d.battery.map(|b| b.percent),
                charging: d.battery.map(|b| b.charging).unwrap_or(false),
            })
            .collect();
        if let Some(t) = self.tray.borrow().as_ref() {
            t.update(|t| t.devices = td);
        }
    }

    fn push_state(&self) {
        let ui = self.ui();
        let app = ui.global::<App>();
        let m = self.m.borrow();
        app.set_state(state_ui(&m.caps, &m.state));
    }

    fn push_all(&self) {
        let ui = self.ui();
        let app = ui.global::<App>();
        {
            let m = self.m.borrow();
            if let Some(i) = &m.info {
                app.set_info(info_ui(i));
            } else {
                app.set_info(InfoUi::default());
            }
            app.set_caps(caps_ui(&m.caps));
            app.set_onboard_labels(model(
                (1..=m.caps.onboard_profiles.max(1))
                    .map(|i| ss(i.to_string()))
                    .collect(),
            ));
            let pre = presets(&m.caps);
            app.set_button_presets(model(pre.iter().map(|p| ss(p.label())).collect()));
            app.set_buttons(model(
                m.caps
                    .buttons
                    .iter()
                    .map(|b| ButtonUi {
                        index: b.index as i32,
                        name: ss(&b.name),
                        action: ss(m
                            .state
                            .buttons
                            .get(b.index as usize)
                            .map(|a| a.label())
                            .unwrap_or_else(|| "—".into())),
                    })
                    .collect(),
            ));
            app.set_needs_definition(
                m.caps
                    .keyboard
                    .as_ref()
                    .map(|k| k.rows == 0)
                    .unwrap_or(false)
                    && m.state.keymap.is_none(),
            );
            app.set_macro_slot_labels(model(
                (0..m.caps.macros.as_ref().map(|x| x.slots).unwrap_or(0))
                    .map(|i| ss(tr!("Emplacement M{}", "Slot M{}", i)))
                    .collect(),
            ));
        }
        self.push_state();
        self.push_keys();
        self.push_profiles();
    }

    fn push_keys(&self) {
        let ui = self.ui();
        let app = ui.global::<App>();
        let m = self.m.borrow();
        let (Some(layout), Some(keymap)) = (&m.state.layout, &m.state.keymap) else {
            app.set_keys(model(vec![]));
            return;
        };
        let keys: Vec<KeyUi> = layout
            .keys
            .iter()
            .map(|k| {
                let code = keymap.get(m.layer, k.row, k.col).unwrap_or(0);
                let label = keycap(code);
                let small = label.chars().count() > 4 && !label.contains(' ');
                KeyUi {
                    x: k.x,
                    y: k.y,
                    w: k.w,
                    h: k.h,
                    row: k.row as i32,
                    col: k.col as i32,
                    label: ss(label),
                    code: code as i32,
                    kind: key_kind(code),
                    small,
                }
            })
            .collect();
        app.set_kb_width(layout.width.max(1.0));
        app.set_kb_height(layout.height.max(1.0));
        app.set_keys(model(keys));
        app.set_layer(m.layer as i32);
        match m.sel {
            Some((r, c)) => {
                app.set_sel_row(r as i32);
                app.set_sel_col(c as i32);
                app.set_sel_label(ss(keycodes::qmk_name(
                    keymap.get(m.layer, r, c).unwrap_or(0),
                )));
            }
            None => {
                app.set_sel_row(-1);
                app.set_sel_col(-1);
            }
        }
        let groups = keycodes::qmk_picker();
        app.set_picker_groups(model(groups.iter().map(|(n, _)| ss(*n)).collect()));
        app.set_picker_group(m.group as i32);
        let codes = groups.get(m.group).map(|g| g.1.clone()).unwrap_or_default();
        app.set_picker_keys(model(
            codes
                .into_iter()
                .map(|c| PickerKey {
                    code: c as i32,
                    label: ss(keycodes::qmk_name(c)),
                })
                .collect(),
        ));
    }

    fn push_profiles(&self) {
        let ui = self.ui();
        let app = ui.global::<App>();
        let m = self.m.borrow();
        let cfg = self.config.lock().unwrap();
        app.set_auto_switch(cfg.auto_switch);
        let items = m
            .info
            .as_ref()
            .and_then(|i| cfg.devices.get(&i.vidpid()))
            .map(|dp| {
                dp.profiles
                    .iter()
                    .map(|p| NamedItem {
                        name: ss(&p.name),
                        detail: ss(p.apps.join(", ")),
                        active: dp.fallback.as_deref() == Some(p.name.as_str()),
                    })
                    .collect()
            })
            .unwrap_or_default();
        app.set_profiles(model(items));
    }

    fn push_macros(&self) {
        let ui = self.ui();
        let app = ui.global::<App>();
        let m = self.m.borrow();
        let cfg = self.config.lock().unwrap();
        app.set_macros(model(
            cfg.macros
                .iter()
                .map(|x| NamedItem {
                    name: ss(&x.name),
                    detail: ss(tr!("{} étape(s)", "{} step(s)", x.steps.len())),
                    active: false,
                })
                .collect(),
        ));
        let idx = m.macro_idx.min(cfg.macros.len().saturating_sub(1));
        app.set_macro_index(idx as i32);
        if let Some(cur) = cfg.macros.get(idx) {
            app.set_macro_name(ss(&cur.name));
            app.set_macro_steps(model(cur.steps.iter().map(macro_step_ui).collect()));
        } else {
            app.set_macro_name(SharedString::new());
            app.set_macro_steps(model(vec![]));
        }
        app.set_macro_recording(m.recording.is_some());
    }

    fn save_config(&self) {
        if let Err(e) = self.config.lock().unwrap().save() {
            log::warn!("config save: {e}");
        }
    }

    /// Colours from the configuration, or from KDE when "follow the desktop theme" is on.
    pub fn apply_theme(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let cfg = self.config.lock().unwrap().theme.clone();
        let (mut seed, mut dark) = (
            (
                (cfg.seed >> 16) as u8,
                (cfg.seed >> 8) as u8,
                cfg.seed as u8,
            ),
            cfg.dark,
        );
        let mut mode = if !cfg.dark {
            theme::Mode::Light
        } else if cfg.amoled {
            theme::Mode::Amoled
        } else {
            theme::Mode::Dark
        };
        if cfg.follow_system {
            let d = crate::desktop_theme::cached();
            if let Some(a) = d.accent {
                seed = a;
            }
            if let Some(dk) = d.dark {
                dark = dk;
                mode = if dk {
                    theme::Mode::Dark
                } else {
                    theme::Mode::Light
                };
            }
        }
        let t = ui.global::<Theme>();
        t.set_dark(dark);
        for (name, c) in theme::scheme(seed, mode).0 {
            match name {
                "primary" => t.set_primary(c),
                "on-primary" => t.set_on_primary(c),
                "primary-container" => t.set_primary_container(c),
                "on-primary-container" => t.set_on_primary_container(c),
                "secondary" => t.set_secondary(c),
                "on-secondary" => t.set_on_secondary(c),
                "secondary-container" => t.set_secondary_container(c),
                "on-secondary-container" => t.set_on_secondary_container(c),
                "tertiary" => t.set_tertiary(c),
                "on-tertiary" => t.set_on_tertiary(c),
                "tertiary-container" => t.set_tertiary_container(c),
                "on-tertiary-container" => t.set_on_tertiary_container(c),
                "error" => t.set_error(c),
                "on-error" => t.set_on_error(c),
                "error-container" => t.set_error_container(c),
                "on-error-container" => t.set_on_error_container(c),
                "surface" => t.set_surface(c),
                "surface-bright" => t.set_surface_bright(c),
                "surface-container-lowest" => t.set_surface_container_lowest(c),
                "surface-container-low" => t.set_surface_container_low(c),
                "surface-container" => t.set_surface_container(c),
                "surface-container-high" => t.set_surface_container_high(c),
                "surface-container-highest" => t.set_surface_container_highest(c),
                "on-surface" => t.set_on_surface(c),
                "on-surface-variant" => t.set_on_surface_variant(c),
                "outline" => t.set_outline(c),
                "outline-variant" => t.set_outline_variant(c),
                "inverse-surface" => t.set_inverse_surface(c),
                "inverse-on-surface" => t.set_inverse_on_surface(c),
                "inverse-primary" => t.set_inverse_primary(c),
                "success" => t.set_success(c),
                "warning" => t.set_warning(c),
                _ => {}
            }
        }
        ui.global::<App>()
            .set_seed(Color::from_rgb_u8(seed.0, seed.1, seed.2));
    }

    fn udev_opts(&self) -> UdevOptions {
        let c = self.config.lock().unwrap();
        UdevOptions {
            uinput: c.udev_uinput,
        }
    }

    fn probe_opts(&self) -> ProbeOptions {
        let c = self.config.lock().unwrap();
        ProbeOptions {
            demo: c.demo_devices,
            prefer_bridges: c.prefer_bridges,
            aggressive: c.aggressive_probe,
        }
    }

    fn push_settings(&self) {
        let ui = self.ui();
        let app = ui.global::<App>();
        {
            let c = self.config.lock().unwrap();
            app.set_opt_uinput(c.udev_uinput);
            app.set_opt_follow_system(c.theme.follow_system);
            app.set_theme_mode(if !c.theme.dark {
                0
            } else if c.theme.amoled {
                2
            } else {
                1
            });
            app.set_language_index(match c.language.as_str() {
                "fr" => 1,
                "en" => 2,
                _ => 0,
            });
            app.set_opt_custom_titlebar(c.custom_titlebar);
            app.set_opt_developer(c.developer_mode);
            app.set_opt_demo(c.demo_devices);
            app.set_opt_bridges(c.prefer_bridges);
            app.set_opt_aggressive(c.aggressive_probe);
            app.set_opt_auto_update(c.auto_update_check);
            app.set_opt_auto_install(c.auto_update_install);
            app.set_opt_start_hidden(c.start_hidden);
            app.set_opt_background(c.keep_in_background);
            app.set_opt_reduced_motion(c.reduced_motion);
            ui.global::<Theme>().set_reduce_motion(c.reduced_motion);
        }
        app.set_opt_autostart(system::autostart_enabled());
        app.set_menu_integrated(system::menu_integrated());
        let manager = system::menu_manager();
        app.set_menu_managed_elsewhere(manager.is_some());
        app.set_menu_manager(ss(manager.unwrap_or_default()));
        app.set_is_appimage(upd::appimage_path().is_some());
        app.set_can_self_update(upd::appimage_path().is_some());
        app.set_tray_available(self.tray.borrow().is_some());
        app.set_udev_preview(ss(udev::generate(self.udev_opts())));
        app.set_udev_installed(udev::installed().is_some());
        app.set_udev_current(udev::is_current(self.udev_opts()));
    }

    /// Start or stop the tray icon to follow the "keep in background" option.
    pub fn sync_tray(&self) {
        let want = self.config.lock().unwrap().keep_in_background;
        let has = self.tray.borrow().is_some();
        if want && !has {
            *self.tray.borrow_mut() = crate::tray::spawn();
            self.push_devices();
        } else if !want && has {
            if let Some(t) = self.tray.borrow_mut().take() {
                let _ = t.shutdown();
            }
        }
        self.ui()
            .global::<App>()
            .set_tray_available(self.tray.borrow().is_some());
    }

    // ---------------------------------------------------------------- updates
    fn set_update(&self, state: i32, text: impl Into<String>) {
        let ui = self.ui();
        let app = ui.global::<App>();
        app.set_update_state(state);
        app.set_update_text(ss(text.into()));
    }

    pub fn check_updates(&self, silent: bool) {
        let state = self.ui().global::<App>().get_update_state();
        if state == 1 || state == 4 {
            return;
        }
        if !silent {
            self.set_update(1, tr!("Connexion à GitHub…", "Contacting GitHub…"));
        }
        std::thread::spawn(move || {
            let r = upd::check().map_err(|e| e.to_string());
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ctx) = CTX.with(|c| c.borrow().clone()) {
                    ctx.on_checked(r, silent);
                }
            });
        });
    }

    fn on_checked(&self, r: Result<Check, String>, silent: bool) {
        let ui = self.ui();
        let app = ui.global::<App>();
        match r {
            Ok(Check::UpToDate(v)) => {
                self.config.lock().unwrap().last_update_check = upd::now();
                self.save_config();
                self.set_update(
                    2,
                    tr!(
                        "Vous utilisez la dernière version (dernière publiée : {}).",
                        "You are using the latest version (latest published: {}).",
                        v
                    ),
                );
            }
            Ok(Check::Available(rel)) => {
                self.config.lock().unwrap().last_update_check = upd::now();
                self.save_config();
                app.set_update_version(ss(&rel.version));
                app.set_update_notes(ss(rel.notes.trim()));
                let auto = {
                    let c = self.config.lock().unwrap();
                    c.auto_update_install
                        && c.skipped_version.as_deref() != Some(rel.version.as_str())
                };
                let installable =
                    upd::appimage_path().is_some() && rel.asset.is_some() && rel.checksum.is_some();
                let msg = if upd::appimage_path().is_some() {
                    if installable {
                        tr!("Version {} publiée. Téléchargement vérifié (SHA-256) puis remplacement de l'AppImage.", "Version {} published. Verified download (SHA-256), then the AppImage is replaced.", rel.version)
                    } else if rel.asset.is_some() {
                        tr!("Version {} publiée sans somme SHA-256 : installation automatique refusée, téléchargez-la depuis GitHub.", "Version {} published without a SHA-256 file: automatic installation refused, download it from GitHub.", rel.version)
                    } else {
                        tr!("Version {} publiée, mais sans AppImage x86_64 : téléchargez-la depuis GitHub.", "Version {} published, but without an x86_64 AppImage: download it from GitHub.", rel.version)
                    }
                } else {
                    tr!(
                        "Version {} publiée sur GitHub.",
                        "Version {} published on GitHub.",
                        rel.version
                    )
                };
                app.set_can_self_update(installable);
                let v = rel.version.clone();
                if let Some(t) = self.tray.borrow().as_ref() {
                    t.update(|t| t.update = Some(v.clone()));
                }
                *self.release.borrow_mut() = Some(rel);
                self.set_update(3, msg);
                if auto && installable {
                    self.install_update();
                } else if silent {
                    self.toast(
                        tr!(
                            "OpenMKey {} est disponible — voir Paramètres",
                            "OpenMKey {} is available — see Settings",
                            v
                        ),
                        false,
                    );
                }
            }
            Err(e) => {
                if silent {
                    self.set_update(0, "");
                } else {
                    self.set_update(
                        6,
                        tr!("Vérification impossible : {}", "Check failed: {}", e),
                    );
                }
            }
        }
    }

    pub fn install_update(&self) {
        let Some(rel) = self.release.borrow().clone() else {
            return;
        };
        if upd::appimage_path().is_none() || rel.asset.is_none() || rel.checksum.is_none() {
            system::open_url(&rel.page);
            return;
        }
        self.set_update(
            4,
            tr!(
                "Téléchargement de la version {}…",
                "Downloading version {}…",
                rel.version
            ),
        );
        self.ui().global::<App>().set_update_progress(0.0);
        std::thread::spawn(move || {
            let mut last = std::time::Instant::now();
            let r = upd::install(&rel, |done, total| {
                if last.elapsed() > Duration::from_millis(80) || done >= total {
                    last = std::time::Instant::now();
                    let p = done as f32 / total.max(1) as f32;
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ctx) = CTX.with(|c| c.borrow().clone()) {
                            if let Some(ui) = ctx.ui.upgrade() {
                                ui.global::<App>().set_update_progress(p);
                            }
                        }
                    });
                }
            })
            .map_err(|e| e.to_string());
            let version = rel.version.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ctx) = CTX.with(|c| c.borrow().clone()) {
                    match r {
                        Ok(path) => {
                            *ctx.installed.borrow_mut() = Some(path);
                            system::refresh_entries();
                            ctx.set_update(5, tr!("La version {} est installée et vérifiée. Elle sera utilisée au prochain lancement.", "Version {} is installed and verified. It will be used next time.", version));
                            ctx.toast(
                                tr!(
                                    "OpenMKey {} installé — redémarrez pour l'utiliser",
                                    "OpenMKey {} installed — restart to use it",
                                    version
                                ),
                                false,
                            );
                        }
                        Err(e) => ctx.set_update(
                            6,
                            tr!("Échec de la mise à jour : {}", "Update failed: {}", e),
                        ),
                    }
                }
            });
        });
    }

    pub fn start_update_schedule(&self) {
        // First check a few seconds after start-up, then every 12 h.
        let enabled = self.config.lock().unwrap().auto_update_check;
        if enabled {
            slint::Timer::single_shot(Duration::from_secs(4), || {
                if let Some(ctx) = CTX.with(|c| c.borrow().clone()) {
                    ctx.check_updates(true);
                }
            });
        }
        self.update_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(12 * 3600),
            || {
                if let Some(ctx) = CTX.with(|c| c.borrow().clone()) {
                    if ctx.config.lock().unwrap().auto_update_check {
                        ctx.check_updates(true);
                    }
                }
            },
        );
    }

    /// Optimistic local update + device write.
    fn change(&self, s: Setting, local: impl FnOnce(&mut DeviceState)) {
        local(&mut self.m.borrow_mut().state);
        self.push_state();
        self.send(Cmd::Apply(s));
    }

    fn with_macro(&self, f: impl FnOnce(&mut Macro)) {
        let idx = self.m.borrow().macro_idx;
        {
            let mut c = self.config.lock().unwrap();
            if c.macros.is_empty() {
                c.macros.push(Macro {
                    name: "Macro 1".into(),
                    ..Default::default()
                });
            }
            let i = idx.min(c.macros.len() - 1);
            f(&mut c.macros[i]);
        }
        self.save_config();
        self.push_macros();
    }
}

pub fn install(
    ui: &AppWindow,
    tx: Sender<Cmd>,
    rx: Receiver<Event>,
    config: Arc<Mutex<Config>>,
) -> Rc<Ctx> {
    let ctx = Rc::new(Ctx {
        ui: ui.as_weak(),
        tx,
        rx,
        m: RefCell::new(UiModel::default()),
        config,
        log: Rc::new(VecModel::default()),
        tray: RefCell::new(None),
        release: RefCell::new(None),
        installed: RefCell::new(None),
        update_timer: slint::Timer::default(),
    });
    CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));
    let app = ui.global::<App>();
    app.set_version(ss(VERSION));
    if let Some(p) = std::env::var("OPENMKEY_START_PAGE")
        .ok()
        .and_then(|p| p.parse::<i32>().ok())
    {
        app.set_page(p);
    }
    app.set_log(ModelRc::from(ctx.log.clone()));
    app.set_watch_backend(ss(openmkey_core::appwatch::backend_label()));
    app.set_catalogue(model(
        openmkey_core::drivers::catalogue()
            .into_iter()
            .map(|(a, b, c)| NamedItem {
                name: ss(format!("{a} — {b}")),
                detail: ss(c),
                active: false,
            })
            .collect(),
    ));
    app.set_macro_key_labels(model(
        MACRO_KEYS
            .iter()
            .map(|k| ss(keycodes::hid_usage_name(*k)))
            .collect(),
    ));
    let d = system::distro();
    app.set_distro_name(ss(&d.name));
    app.set_ratbag_command(ss(system::ratbag_command(&d)));
    app.set_openrazer_command(ss(system::openrazer_command(&d)));
    ctx.sync_tray();
    {
        let last = ctx.config.lock().unwrap().last_update_check;
        let txt = if last == 0 {
            tr!("Aucune vérification pour l'instant.", "Not checked yet.").to_string()
        } else {
            let mins = upd::now().saturating_sub(last) / 60;
            match mins {
                0..=1 => tr!(
                    "Dernière vérification : à l'instant.",
                    "Last check: just now."
                )
                .to_string(),
                2..=59 => tr!(
                    "Dernière vérification : il y a {} min.",
                    "Last check: {} min ago.",
                    mins
                ),
                60..=2879 => tr!(
                    "Dernière vérification : il y a {} h.",
                    "Last check: {} h ago.",
                    mins / 60
                ),
                _ => tr!(
                    "Dernière vérification : il y a {} jours.",
                    "Last check: {} days ago.",
                    mins / 1440
                ),
            }
        };
        app.set_update_text(ss(txt));
    }
    ctx.apply_theme();
    ctx.push_settings();
    ctx.push_macros();
    ctx.push_all();

    macro_rules! cb {
        ($name:ident, |$c:ident $(, $a:ident : $t:ty)*| $body:block) => {{
            let ctx = ctx.clone();
            app.$name(move |$($a: $t),*| {
                let $c = &ctx;
                $body
            });
        }};
    }

    cb!(on_select_device, |c, id: SharedString| {
        c.send(Cmd::Select(id.to_string()));
    });
    cb!(on_refresh, |c| {
        c.send(Cmd::Refresh);
    });
    cb!(on_reload, |c| {
        c.send(Cmd::Reload);
    });
    cb!(on_set_dpi, |c, stage: i32, x: i32, y: i32| {
        let (x, y, st) = (x.max(1) as u32, y.max(1) as u32, stage.max(0) as usize);
        c.change(Setting::Dpi { stage: st, x, y }, |s| {
            if let Some(d) = s.dpi_stages.get_mut(st) {
                d.x = x;
                d.y = y;
            }
        });
    });
    cb!(on_set_stage_color, |c, stage: i32, color: Color| {
        let st = stage.max(0) as usize;
        let v = rgb(color);
        c.change(
            Setting::StageColor {
                stage: st,
                color: v,
            },
            |s| {
                if let Some(d) = s.dpi_stages.get_mut(st) {
                    d.color = v;
                }
            },
        );
    });
    cb!(on_set_stage_count, |c, n: i32| {
        let n = n.max(1) as usize;
        c.change(Setting::StageCount(n), |s| {
            while s.dpi_stages.len() < n {
                let i = s.dpi_stages.len();
                let last = s.dpi_stages.last().map(|d| d.x).unwrap_or(800);
                s.dpi_stages.push(DpiStage {
                    x: last,
                    y: last,
                    color: STAGE_COLORS[i % 8],
                });
            }
            s.dpi_stages.truncate(n);
            s.active_stage = s.active_stage.min(n - 1);
        });
    });
    cb!(on_set_active_stage, |c, i: i32| {
        let i = i.max(0) as usize;
        c.change(Setting::ActiveStage(i), |s| s.active_stage = i);
    });
    cb!(on_set_polling, |c, hz: i32| {
        let hz = hz.max(1) as u32;
        c.change(Setting::PollingRate(hz), |s| s.polling_hz = Some(hz));
    });
    cb!(on_set_lod, |c, t: i32| {
        let t = t.max(1) as u32;
        c.change(Setting::LiftOff(t), |s| s.lod_tenths = Some(t));
    });
    cb!(on_set_toggle, |c, name: SharedString, v: bool| {
        type Local = Box<dyn FnOnce(&mut DeviceState)>;
        let (setting, f): (Setting, Local) = match name.as_str() {
            "motion-sync" => (Setting::MotionSync(v), Box::new(move |s| s.motion_sync = v)),
            "ripple" => (
                Setting::RippleControl(v),
                Box::new(move |s| s.ripple_control = v),
            ),
            "angle" => (
                Setting::AngleSnapping(v),
                Box::new(move |s| s.angle_snapping = v),
            ),
            "long-range" => (Setting::LongRange(v), Box::new(move |s| s.long_range = v)),
            "power-save" => (Setting::PowerSave(v), Box::new(move |s| s.power_save = v)),
            "rapid-trigger" => (
                Setting::RapidTrigger(v),
                Box::new(move |s| s.rapid_trigger = v),
            ),
            _ => return,
        };
        c.change(setting, f);
    });
    cb!(on_set_sensor_mode, |c, i: i32| {
        let i = i.max(0) as usize;
        c.change(Setting::SensorMode(i), |s| s.sensor_mode = i);
    });
    cb!(on_set_debounce, |c, ms: i32| {
        let ms = ms.max(0) as u32;
        c.change(Setting::Debounce(ms), |s| s.debounce_ms = Some(ms));
    });
    cb!(on_set_sleep, |c, sec: i32| {
        let sec = sec.max(0) as u32;
        c.change(Setting::SleepTimer(sec), |s| s.sleep_s = Some(sec));
    });
    cb!(on_set_onboard_profile, |c, p: i32| {
        let p = p.max(0) as u8;
        c.change(Setting::ActiveProfile(p), |s| s.active_profile = p);
    });
    cb!(on_set_button, |c, index: i32, preset: i32| {
        let action = {
            let m = c.m.borrow();
            presets(&m.caps).get(preset.max(0) as usize).cloned()
        };
        if let Some(a) = action {
            let idx = index.max(0) as usize;
            let a2 = a.clone();
            c.change(
                Setting::Button {
                    index: idx as u8,
                    action: a,
                },
                move |s| {
                    while s.buttons.len() <= idx {
                        s.buttons.push(ButtonAction::Default);
                    }
                    s.buttons[idx] = a2;
                },
            );
            c.push_all();
        }
    });
    cb!(on_set_sensor_led, |c, color: Color| {
        let v = rgb(color);
        c.change(Setting::SensorLed(v), move |s| s.sensor_led = Some(v));
    });
    cb!(on_undo, |c| {
        c.send(Cmd::Undo);
    });
    cb!(on_restore_session, |c| {
        c.send(Cmd::RestoreSession);
    });
    cb!(on_action, |c, name: SharedString| {
        let s = match name.as_str() {
            "calibrate" => Setting::SurfaceCalibration,
            "pair" => Setting::DonglePair,
            "factory-reset" => Setting::FactoryReset,
            _ => return,
        };
        c.send(Cmd::Apply(s));
    });

    // keyboard
    cb!(on_select_key, |c, r: i32, col: i32| {
        c.m.borrow_mut().sel = Some((r as u8, col as u8));
        c.push_keys();
    });
    cb!(on_set_layer, |c, l: i32| {
        c.m.borrow_mut().layer = l.max(0) as usize;
        c.push_keys();
    });
    cb!(on_pick_group, |c, g: i32| {
        c.m.borrow_mut().group = g.max(0) as usize;
        c.push_keys();
    });
    cb!(on_assign_key, |c, code: i32| {
        let (sel, layer) = {
            let m = c.m.borrow();
            (m.sel, m.layer)
        };
        let Some((r, col)) = sel else { return };
        let code = code as u16;
        c.change(
            Setting::Keycode {
                layer: layer as u8,
                row: r,
                col,
                code,
            },
            |s| {
                if let Some(k) = s.keymap.as_mut() {
                    k.set(layer, r, col, code);
                }
            },
        );
        c.push_keys();
    });
    cb!(on_set_actuation, |c, v: i32| {
        let v = v.max(0) as u32;
        c.change(Setting::Actuation(v), |s| s.actuation = Some(v));
    });
    cb!(on_load_definition, |c, path: SharedString| {
        c.send(Cmd::LoadDefinition(path.to_string()));
    });

    // macros
    cb!(on_macro_select, |c, i: i32| {
        c.m.borrow_mut().macro_idx = i.max(0) as usize;
        c.push_macros();
    });
    cb!(on_macro_new, |c| {
        let n = {
            let mut cfg = c.config.lock().unwrap();
            let n = cfg.macros.len();
            cfg.macros.push(Macro {
                name: format!("Macro {}", n + 1),
                ..Default::default()
            });
            n
        };
        c.m.borrow_mut().macro_idx = n;
        c.save_config();
        c.push_macros();
    });
    cb!(on_macro_delete, |c| {
        let idx = c.m.borrow().macro_idx;
        {
            let mut cfg = c.config.lock().unwrap();
            if idx < cfg.macros.len() {
                cfg.macros.remove(idx);
            }
        }
        c.m.borrow_mut().macro_idx = idx.saturating_sub(1);
        c.save_config();
        c.push_macros();
    });
    cb!(on_macro_rename, |c, name: SharedString| {
        let name = name.to_string();
        let idx = c.m.borrow().macro_idx;
        {
            let mut cfg = c.config.lock().unwrap();
            if let Some(m) = cfg.macros.get_mut(idx) {
                m.name = name;
            }
        }
        c.save_config();
        let ui = c.ui();
        let app = ui.global::<App>();
        let cfg = c.config.lock().unwrap();
        app.set_macros(model(
            cfg.macros
                .iter()
                .map(|x| NamedItem {
                    name: ss(&x.name),
                    detail: ss(tr!("{} étape(s)", "{} step(s)", x.steps.len())),
                    active: false,
                })
                .collect(),
        ));
    });
    cb!(on_macro_add, |c, kind: i32, value: i32| {
        let step = match kind {
            5 => MacroStep::MouseClick(mouse_btn(value)),
            6 => MacroStep::Delay(value.max(1) as u32),
            7 => MacroStep::LoopStart(value.max(1) as u16),
            8 => MacroStep::LoopEnd,
            _ => return,
        };
        c.with_macro(|m| m.steps.push(step));
    });
    cb!(on_macro_add_key, |c, kind: i32, idx: i32| {
        let Some(k) = MACRO_KEYS.get(idx.max(0) as usize).copied() else {
            return;
        };
        let step = match kind {
            0 => MacroStep::KeyDown(k),
            1 => MacroStep::KeyUp(k),
            _ => MacroStep::KeyTap(k),
        };
        c.with_macro(|m| m.steps.push(step));
    });
    cb!(on_macro_remove, |c, i: i32| {
        c.with_macro(|m| {
            if (i as usize) < m.steps.len() {
                m.steps.remove(i as usize);
            }
        });
    });
    cb!(on_macro_move, |c, i: i32, dir: i32| {
        c.with_macro(|m| {
            let j = i + dir;
            if i >= 0 && j >= 0 && (i as usize) < m.steps.len() && (j as usize) < m.steps.len() {
                m.steps.swap(i as usize, j as usize);
            }
        });
    });
    cb!(on_macro_value, |c, i: i32, v: i32| {
        c.with_macro(|m| {
            if let Some(s) = m.steps.get_mut(i.max(0) as usize) {
                match s {
                    MacroStep::Delay(d) => *d = v.max(1) as u32,
                    MacroStep::LoopStart(n) => *n = v.max(1) as u16,
                    _ => {}
                }
            }
        });
    });
    cb!(on_macro_toggle_record, |c| {
        let on = {
            let mut m = c.m.borrow_mut();
            m.recording = if m.recording.is_some() {
                None
            } else {
                Some(Instant::now())
            };
            m.last_event = None;
            m.held.clear();
            m.recording.is_some()
        };
        if on {
            c.with_macro(|m| m.steps.clear());
        }
        c.push_macros();
    });
    cb!(
        on_macro_record_text,
        |c, text: SharedString, pressed: bool| {
            let Some(u) = text_to_usage(&text) else {
                return;
            };
            let delay = {
                let mut m = c.m.borrow_mut();
                if m.recording.is_none() {
                    return;
                }
                if pressed && !m.held.insert(u) {
                    return; // auto-repeat
                }
                if !pressed && !m.held.remove(&u) {
                    return;
                }
                let now = Instant::now();
                let d = m
                    .last_event
                    .map(|t| now.duration_since(t).as_millis() as u32);
                m.last_event = Some(now);
                d
            };
            c.with_macro(|m| {
                if let Some(d) = delay {
                    let d = (d + 5) / 10 * 10;
                    if d >= 10 {
                        m.steps.push(MacroStep::Delay(d.min(5000)));
                    }
                }
                m.steps.push(if pressed {
                    MacroStep::KeyDown(u)
                } else {
                    MacroStep::KeyUp(u)
                });
            });
        }
    );
    cb!(on_macro_play, |c| {
        let idx = c.m.borrow().macro_idx;
        let m = c.config.lock().unwrap().macros.get(idx).cloned();
        if let Some(m) = m {
            if let Err(e) = m.validate() {
                c.toast(e.to_string(), true);
                return;
            }
            c.ui().global::<App>().set_macro_playing(true);
            c.send(Cmd::MacroPlay(m));
        }
    });
    cb!(on_macro_upload, |c, slot: i32| {
        let idx = c.m.borrow().macro_idx;
        let m = c.config.lock().unwrap().macros.get(idx).cloned();
        if let Some(m) = m {
            if let Err(e) = m.validate() {
                c.toast(e.to_string(), true);
                return;
            }
            c.send(Cmd::Apply(Setting::Macro {
                slot: slot.max(0) as u8,
                value: m,
            }));
        }
    });

    // profiles
    cb!(on_profile_save, |c, name: SharedString| {
        let (vp, settings) = {
            let m = c.m.borrow();
            let Some(i) = &m.info else { return };
            (i.vidpid(), m.state.to_settings(&m.caps))
        };
        let name = if name.trim().is_empty() {
            tr!("Profil {}", "Profile {}", chrono_like())
        } else {
            name.trim().to_string()
        };
        {
            let mut cfg = c.config.lock().unwrap();
            let dp = cfg.device(&vp);
            if let Some(p) = dp.profiles.iter_mut().find(|p| p.name == name) {
                p.settings = settings;
            } else {
                dp.profiles.push(SoftwareProfile {
                    name: name.clone(),
                    settings,
                    apps: vec![],
                });
            }
        }
        c.save_config();
        c.push_profiles();
        c.toast(
            tr!("Profil « {} » enregistré", "Profile “{}” saved", name),
            false,
        );
    });
    cb!(on_profile_apply, |c, i: i32| {
        let p = {
            let m = c.m.borrow();
            let cfg = c.config.lock().unwrap();
            m.info
                .as_ref()
                .and_then(|inf| cfg.devices.get(&inf.vidpid()))
                .and_then(|d| d.profiles.get(i as usize))
                .cloned()
        };
        if let Some(p) = p {
            c.send(Cmd::ApplyProfile {
                name: p.name,
                settings: p.settings,
            });
        }
    });
    cb!(on_profile_delete, |c, i: i32| {
        let vp = c.m.borrow().info.as_ref().map(|x| x.vidpid());
        if let Some(vp) = vp {
            let mut cfg = c.config.lock().unwrap();
            let dp = cfg.device(&vp);
            if (i as usize) < dp.profiles.len() {
                let p = dp.profiles.remove(i as usize);
                if dp.fallback.as_deref() == Some(p.name.as_str()) {
                    dp.fallback = None;
                }
            }
        }
        c.save_config();
        c.push_profiles();
    });
    cb!(on_profile_apps, |c, i: i32, apps: SharedString| {
        let vp = c.m.borrow().info.as_ref().map(|x| x.vidpid());
        if let Some(vp) = vp {
            let mut cfg = c.config.lock().unwrap();
            if let Some(p) = cfg.device(&vp).profiles.get_mut(i as usize) {
                p.apps = apps
                    .split(',')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
        }
        c.save_config();
        c.push_profiles();
        c.toast(
            tr!(
                "Règles d'application enregistrées",
                "Application rules saved"
            ),
            false,
        );
    });
    cb!(on_profile_fallback, |c, i: i32| {
        let vp = c.m.borrow().info.as_ref().map(|x| x.vidpid());
        if let Some(vp) = vp {
            let mut cfg = c.config.lock().unwrap();
            let dp = cfg.device(&vp);
            let name = dp.profiles.get(i as usize).map(|p| p.name.clone());
            dp.fallback = if dp.fallback == name { None } else { name };
        }
        c.save_config();
        c.push_profiles();
    });
    cb!(on_set_auto_switch, |c, v: bool| {
        c.config.lock().unwrap().auto_switch = v;
        c.save_config();
        c.push_profiles();
    });

    // console
    cb!(on_raw_send, |c, text: SharedString, kind: i32, len: i32| {
        match parse_hex(&text) {
            Some(d) if !d.is_empty() => {
                let k = match kind {
                    1 => RawKind::Feature,
                    2 => RawKind::GetFeature,
                    3 => RawKind::Read,
                    _ => RawKind::Output,
                };
                c.send(Cmd::RawSend {
                    data: d,
                    kind: k,
                    len: len.max(0) as usize,
                });
            }
            _ => c.toast(
                tr!(
                    "Saisie hexadécimale invalide (ex. 08 03 00 4A)",
                    "Invalid hex input (e.g. 08 03 00 4A)"
                ),
                true,
            ),
        }
    });
    cb!(on_set_sniff, |c, v: bool| {
        c.ui().global::<App>().set_sniff(v);
        c.send(Cmd::Sniff(v));
    });
    cb!(on_clear_log, |c| {
        c.log.set_vec(vec![]);
    });

    // settings
    cb!(on_set_theme_mode, |c, mode: i32| {
        {
            let mut cfg = c.config.lock().unwrap();
            cfg.theme.dark = mode != 0;
            cfg.theme.amoled = mode == 2;
        }
        c.save_config();
        c.apply_theme();
        c.push_settings();
    });
    cb!(on_set_language, |c, i: i32| {
        let code = match i {
            1 => "fr",
            2 => "en",
            _ => "auto",
        };
        c.config.lock().unwrap().language = code.into();
        c.save_config();
        crate::apply_language(code);
        c.push_settings();
        c.push_all();
        c.push_devices();
        c.toast(
            tr!(
                "Langue changée. Les noms d'appareils suivront au prochain lancement.",
                "Language changed. Device names follow at the next start."
            ),
            false,
        );
    });
    // window (custom title bar): moving and resizing are left to the compositor.
    cb!(on_window_drag, |c| {
        if let Some(ui) = c.ui.upgrade() {
            ui.window().with_winit_window(|w| {
                let _ = w.drag_window();
            });
            end_pointer_grab(&ui);
        }
    });
    cb!(on_window_resize, |c, dir: i32| {
        use slint::winit_030::winit::window::ResizeDirection as D;
        let d = match dir {
            0 => D::East,
            1 => D::North,
            2 => D::NorthEast,
            3 => D::NorthWest,
            4 => D::South,
            5 => D::SouthEast,
            6 => D::SouthWest,
            _ => D::West,
        };
        if let Some(ui) = c.ui.upgrade() {
            ui.window().with_winit_window(|w| {
                let _ = w.drag_resize_window(d);
            });
            end_pointer_grab(&ui);
        }
    });
    cb!(on_window_minimize, |c| {
        if let Some(ui) = c.ui.upgrade() {
            ui.window().set_minimized(true);
        }
        crate::release_memory();
    });
    cb!(on_window_maximize, |c| {
        if let Some(ui) = c.ui.upgrade() {
            let w = ui.window();
            w.set_maximized(!w.is_maximized());
        }
    });
    cb!(on_window_close, |c| {
        let keep = c.config.lock().unwrap().keep_in_background;
        if keep {
            hide_window();
        } else {
            quit();
        }
    });
    cb!(on_set_seed, |c, color: Color| {
        c.config.lock().unwrap().theme.seed = rgb(color).to_u32();
        c.save_config();
        c.apply_theme();
    });
    cb!(on_set_option, |c, name: SharedString, v: bool| {
        {
            let mut cfg = c.config.lock().unwrap();
            match name.as_str() {
                "demo" => cfg.demo_devices = v,
                "bridges" => cfg.prefer_bridges = v,
                "aggressive" => cfg.aggressive_probe = v,
                "follow-system" => cfg.theme.follow_system = v,
                "custom-titlebar" => cfg.custom_titlebar = v,
                "developer" => cfg.developer_mode = v,
                "uinput" => cfg.udev_uinput = v,
                "auto-update" => cfg.auto_update_check = v,
                "auto-install" => cfg.auto_update_install = v,
                "start-hidden" => cfg.start_hidden = v,
                "background" => cfg.keep_in_background = v,
                "reduced-motion" => cfg.reduced_motion = v,
                _ => {}
            }
        }
        if name.as_str() == "autostart" {
            if let Err(e) = system::set_autostart(v) {
                c.toast(tr!("Démarrage automatique : {}", "Autostart: {}", e), true);
            }
        }
        c.save_config();
        if name.as_str() == "follow-system" {
            c.apply_theme();
        }
        if name.as_str() == "developer" && !v && c.ui().global::<App>().get_page() == 3 {
            c.ui().global::<App>().set_page(4);
        }
        if name.as_str() == "custom-titlebar" {
            c.toast(
                tr!(
                    "Appliqué à la prochaine ouverture de la fenêtre",
                    "Applied the next time the window opens"
                ),
                false,
            );
        }
        if name.as_str() == "background" {
            c.sync_tray();
        }
        if name.as_str() == "auto-update" && v {
            c.check_updates(false);
        }
        c.push_settings();
        if matches!(name.as_str(), "demo" | "bridges" | "aggressive") {
            c.send(Cmd::SetOptions(c.probe_opts()));
        }
    });
    cb!(on_install_udev, |c| {
        c.send(Cmd::InstallUdev(c.udev_opts()));
    });
    cb!(on_copy_text, |c, text: SharedString| {
        match copy_to_clipboard(&text) {
            Ok(how) => c.toast(tr!("Copié ({})", "Copied ({})", how), false),
            Err(e) => c.toast(e, true),
        }
    });
    cb!(on_check_updates, |c| {
        c.check_updates(false);
    });
    cb!(on_install_update, |c| {
        c.install_update();
    });
    cb!(on_restart_app, |c| {
        let p = c.installed.borrow().clone().or_else(upd::appimage_path);
        if let Some(p) = p {
            c.save_config();
            upd::restart(&p);
        }
    });
    cb!(on_open_url, |c, what: SharedString| {
        let url = match what.as_str() {
            "release" => c
                .release
                .borrow()
                .as_ref()
                .map(|r| r.page.clone())
                .unwrap_or_else(|| format!("{}/releases", upd::REPO_URL)),
            "repo" => upd::REPO_URL.to_string(),
            other => other.to_string(),
        };
        system::open_url(&url);
    });
    cb!(on_integrate_menu, |c, on: bool| {
        let r = if on {
            system::integrate_menu()
        } else {
            system::remove_menu().map(|_| system::MenuResult::Added)
        };
        match r {
            Ok(system::MenuResult::ManagedBy(m)) => c.toast(
                tr!(
                    "Déjà intégré par {} : pas d'entrée en double",
                    "Already integrated by {}: no duplicate entry",
                    m
                ),
                false,
            ),
            Ok(_) => c.toast(
                if on {
                    tr!(
                        "OpenMKey ajouté au menu des applications",
                        "OpenMKey added to the application menu"
                    )
                } else {
                    tr!("Entrée de menu retirée", "Menu entry removed")
                },
                false,
            ),
            Err(e) => c.toast(
                tr!("Menu des applications : {}", "Application menu: {}", e),
                true,
            ),
        }
        c.push_settings();
    });
    cb!(on_rerun_onboarding, |c| {
        let ui = c.ui();
        let app = ui.global::<App>();
        app.set_onboarding_step(0);
        app.set_onboarding(true);
        c.send(Cmd::Refresh);
    });
    cb!(on_onboarding_finish, |c| {
        c.config.lock().unwrap().onboarded = true;
        c.save_config();
        let ui = c.ui();
        let app = ui.global::<App>();
        app.set_onboarding(false);
        app.set_page(0);
        app.set_reveal_token(app.get_reveal_token() + 1);
    });
    app.on_hue_color(|h| theme::hsv(h, 0.85, 1.0));
    app.on_format_sleep(|s| ss(format_sleep(s)));
    ctx
}

fn with_ctx(f: impl FnOnce(&Ctx)) {
    if let Some(ctx) = CTX.with(|c| c.borrow().clone()) {
        f(&ctx);
    }
}

static TRAY_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ARGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Remember how this process was started (tray-only or with its window).
pub fn set_tray_only(on: bool, args: &[String]) {
    TRAY_ONLY.store(on, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut a) = ARGS.lock() {
        *a = args.to_vec();
    }
}

/// Replace this process by a new OpenMKey, either tray-only (no GPU driver loaded) or with its
/// window. Settings are saved first; devices keep their configuration (only differences are
/// written when the new process applies the profiles).
fn relaunch(tray: bool) {
    use std::os::unix::process::CommandExt;
    with_ctx(|c| c.save_config());
    // Let a device write in progress finish (at most 3 s).
    let t0 = Instant::now();
    while crate::worker::IO_BUSY.load(std::sync::atomic::Ordering::SeqCst)
        && t0.elapsed() < Duration::from_secs(3)
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut args: Vec<String> = ARGS.lock().map(|a| a.clone()).unwrap_or_default();
    args.retain(|a| {
        !matches!(
            a.as_str(),
            "--background" | "--tray" | "--setup" | "--after-update"
        )
    });
    if tray {
        args.push("--tray".into());
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| "openmkey".into());
    let err = std::process::Command::new(exe)
        .args(&args)
        .env_remove("OPENMKEY_RENDERER_RETRY")
        .exec();
    log::error!("relaunch failed: {err}");
}

/// Show (or raise) the main window. Must run on the UI thread.
pub fn show_window() {
    if TRAY_ONLY.load(std::sync::atomic::Ordering::Relaxed) {
        // Tray-only process: start the full interface (GPU renderer) in its place.
        relaunch(false);
        return;
    }
    with_ctx(|c| {
        if let Some(ui) = c.ui.upgrade() {
            let was_visible = ui.window().is_visible();
            let _ = ui.show();
            ui.window().set_minimized(false);
            if was_visible {
                ui.window().with_winit_window(|w| w.focus_window());
            }
            c.apply_theme();
            c.send(Cmd::Refresh);
        }
    });
}

/// Close to the tray: the window is destroyed, then the process is replaced by a tray-only
/// one, which gives the renderer's and the GPU driver's memory back to the system.
pub fn hide_window() {
    with_ctx(|c| {
        if let Some(ui) = c.ui.upgrade() {
            let _ = ui.hide();
        }
    });
    slint::Timer::single_shot(Duration::from_millis(400), || {
        if std::env::var_os("OPENMKEY_NO_TRAY_RELAUNCH").is_some() {
            crate::release_memory();
        } else {
            relaunch(true);
        }
    });
}

/// The compositor now owns the pointer (move / resize) and the button release will not reach
/// the window: release Slint's pointer grab ourselves, so the next click is handled normally.
fn end_pointer_grab(ui: &AppWindow) {
    use slint::platform::{PointerEventButton, WindowEvent};
    // Deferred: we are inside the press handler, and Slint sets its grab once it returns.
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(1), move || {
        if let Some(ui) = weak.upgrade() {
            let w = ui.window();
            w.dispatch_event(WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(-1.0, -1.0),
                button: PointerEventButton::Left,
            });
            w.dispatch_event(WindowEvent::PointerExited);
        }
    });
}

/// Desktop theme changed (portal signal or kdeglobals rewrite).
pub fn follow_desktop_theme() {
    with_ctx(|c| {
        if c.config.lock().unwrap().theme.follow_system {
            c.apply_theme();
        }
    });
}

pub fn show_updates() {
    show_window();
    with_ctx(|c| c.ui().global::<App>().set_page(4));
}

pub fn quit() {
    with_ctx(|c| c.save_config());
    let _ = slint::quit_event_loop();
}

/// Window close: hide to the tray when "keep in background" is on, otherwise quit.
pub fn on_close() -> slint::CloseRequestResponse {
    let mut keep = false;
    with_ctx(|c| keep = c.config.lock().unwrap().keep_in_background);
    if !keep {
        quit();
    } else {
        // Same path as the title bar's close button: tray-only process.
        slint::Timer::single_shot(Duration::from_millis(400), || {
            if std::env::var_os("OPENMKEY_NO_TRAY_RELAUNCH").is_some() {
                crate::release_memory();
            } else {
                relaunch(true);
            }
        });
    }
    slint::CloseRequestResponse::HideWindow
}

/// Follow the window state chosen by the compositor (KDE shortcuts, double-click, snapping).
pub fn watch_window(ui: &AppWindow) {
    use slint::winit_030::{winit::event::WindowEvent, EventResult};
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |w, ev| {
        match ev {
            WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Moved(_) => {
                // Ask the system after every resize: the window may have been maximised by a
                // keyboard shortcut or by dragging it to a screen edge. On X11 the window manager
                // updates _NET_WM_STATE after the resize itself, so ask again shortly after.
                let max = w.is_maximized();
                if let Some(ui) = weak.upgrade() {
                    ui.global::<App>().set_maximized(max);
                }
                for ms in [120u64, 450] {
                    let weak = weak.clone();
                    slint::Timer::single_shot(Duration::from_millis(ms), move || {
                        if let Some(ui) = weak.upgrade() {
                            let max = ui.window().is_maximized();
                            ui.global::<App>().set_maximized(max);
                        }
                    });
                }
                if w.is_minimized() {
                    crate::release_memory();
                }
            }
            WindowEvent::Occluded(true) => crate::release_memory(),
            _ => {}
        }
        EventResult::Propagate
    });
}

pub fn start_onboarding_if_needed(force: bool) {
    with_ctx(|c| {
        let onboarded = c.config.lock().unwrap().onboarded;
        if force || !onboarded {
            let ui = c.ui();
            let app = ui.global::<App>();
            let step = std::env::var("OPENMKEY_ONBOARD_STEP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            app.set_onboarding_step(step);
            app.set_onboarding(true);
        }
        c.start_update_schedule();
    });
}

pub fn toast(msg: String) {
    with_ctx(|c| c.toast(msg, false));
}

fn chrono_like() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}", secs % 100000)
}

fn copy_to_clipboard(text: &str) -> Result<String, String> {
    use std::io::Write;
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    for (bin, args) in candidates {
        if udev::which(bin).is_none() {
            continue;
        }
        if let Ok(mut child) = std::process::Command::new(bin)
            .args(*args)
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return Ok(tr!("presse-papiers via {}", "clipboard via {}", bin));
        }
    }
    let p = openmkey_core::profiles::config_dir().join("70-openmkey.rules");
    std::fs::create_dir_all(openmkey_core::profiles::config_dir()).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| e.to_string())?;
    Ok(tr!("enregistré dans {}", "saved to {}", p.display()))
}

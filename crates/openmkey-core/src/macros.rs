//! Macro intermediate representation, device encoders and a uinput player.

use crate::model::MouseButton;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MacroStep {
    KeyDown(u8),
    KeyUp(u8),
    KeyTap(u8),
    MouseDown(MouseButton),
    MouseUp(MouseButton),
    MouseClick(MouseButton),
    Delay(u32),
    /// Repeat the steps until the matching `LoopEnd` `count` times.
    LoopStart(u16),
    LoopEnd,
}

impl MacroStep {
    pub fn label(&self) -> String {
        use crate::keycodes::hid_usage_name as n;
        match self {
            MacroStep::KeyDown(k) => format!("↓ {}", n(*k)),
            MacroStep::KeyUp(k) => format!("↑ {}", n(*k)),
            MacroStep::KeyTap(k) => format!("⇅ {}", n(*k)),
            MacroStep::MouseDown(b) => format!("↓ {}", b.label()),
            MacroStep::MouseUp(b) => format!("↑ {}", b.label()),
            MacroStep::MouseClick(b) => format!("⇅ {}", b.label()),
            MacroStep::Delay(ms) => format!("Attendre {ms} ms"),
            MacroStep::LoopStart(n) => crate::tr!("Répéter ×{}", "Repeat ×{}", n),
            MacroStep::LoopEnd => "Fin de boucle".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MacroTrigger {
    #[default]
    Once,
    WhileHeld,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<MacroStep>,
    pub trigger: MacroTrigger,
}

impl Macro {
    /// Expand loops into a flat list (for devices without loop support).
    pub fn flatten(&self, limit: usize) -> Vec<MacroStep> {
        fn rec(steps: &[MacroStep], out: &mut Vec<MacroStep>, limit: usize) -> usize {
            let mut i = 0;
            while i < steps.len() && out.len() < limit {
                match &steps[i] {
                    MacroStep::LoopStart(n) => {
                        // find matching end
                        let mut depth = 0;
                        let mut j = i + 1;
                        while j < steps.len() {
                            match steps[j] {
                                MacroStep::LoopStart(_) => depth += 1,
                                MacroStep::LoopEnd if depth == 0 => break,
                                MacroStep::LoopEnd => depth -= 1,
                                _ => {}
                            }
                            j += 1;
                        }
                        for _ in 0..*n {
                            rec(&steps[i + 1..j.min(steps.len())], out, limit);
                        }
                        i = j + 1;
                        continue;
                    }
                    MacroStep::LoopEnd => {}
                    s => out.push(s.clone()),
                }
                i += 1;
            }
            i
        }
        let mut out = Vec::new();
        rec(&self.steps, &mut out, limit);
        out
    }

    pub fn validate(&self) -> Result<()> {
        let mut depth = 0i32;
        for s in &self.steps {
            match s {
                MacroStep::LoopStart(_) => depth += 1,
                MacroStep::LoopEnd => depth -= 1,
                _ => {}
            }
            if depth < 0 {
                return Err(anyhow!(crate::tr!(
                    "« Fin de boucle » sans « Répéter » correspondant",
                    "“End of loop” without a matching “Repeat”"
                )));
            }
        }
        if depth != 0 {
            return Err(anyhow!(crate::tr!("boucle non fermée", "unclosed loop")));
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ VIA / QMK dynamic macros
const SS_QMK_PREFIX: u8 = 0x01;
const SS_TAP: u8 = 0x01;
const SS_DOWN: u8 = 0x02;
const SS_UP: u8 = 0x03;
const SS_DELAY: u8 = 0x04;

fn mouse_qmk(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 0xD1,
        MouseButton::Right => 0xD2,
        MouseButton::Middle => 0xD3,
        MouseButton::Back => 0xD4,
        MouseButton::Forward => 0xD5,
    }
}

/// Encode one macro as a QMK dynamic-macro string (without the trailing NUL).
pub fn encode_via(m: &Macro) -> Vec<u8> {
    let mut out = Vec::new();
    for s in m.flatten(512) {
        match s {
            MacroStep::KeyDown(k) => out.extend([SS_QMK_PREFIX, SS_DOWN, k]),
            MacroStep::KeyUp(k) => out.extend([SS_QMK_PREFIX, SS_UP, k]),
            MacroStep::KeyTap(k) => out.extend([SS_QMK_PREFIX, SS_TAP, k]),
            MacroStep::MouseDown(b) => out.extend([SS_QMK_PREFIX, SS_DOWN, mouse_qmk(b)]),
            MacroStep::MouseUp(b) => out.extend([SS_QMK_PREFIX, SS_UP, mouse_qmk(b)]),
            MacroStep::MouseClick(b) => out.extend([SS_QMK_PREFIX, SS_TAP, mouse_qmk(b)]),
            MacroStep::Delay(ms) => {
                out.extend([SS_QMK_PREFIX, SS_DELAY]);
                out.extend(ms.to_string().as_bytes());
                out.push(b'|');
            }
            MacroStep::LoopStart(_) | MacroStep::LoopEnd => {}
        }
    }
    out
}

/// Decode a QMK dynamic-macro string.
pub fn decode_via(bytes: &[u8], name: String) -> Macro {
    let mut steps = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == SS_QMK_PREFIX && i + 2 < bytes.len() + 1 {
            let code = *bytes.get(i + 1).unwrap_or(&0);
            match code {
                SS_TAP | SS_DOWN | SS_UP => {
                    let k = *bytes.get(i + 2).unwrap_or(&0);
                    steps.push(match code {
                        SS_TAP => MacroStep::KeyTap(k),
                        SS_DOWN => MacroStep::KeyDown(k),
                        _ => MacroStep::KeyUp(k),
                    });
                    i += 3;
                }
                SS_DELAY => {
                    let mut j = i + 2;
                    let mut ms = 0u32;
                    while j < bytes.len() && bytes[j] != b'|' {
                        if bytes[j].is_ascii_digit() {
                            ms = ms * 10 + (bytes[j] - b'0') as u32;
                        }
                        j += 1;
                    }
                    steps.push(MacroStep::Delay(ms));
                    i = j + 1;
                }
                _ => i += 2,
            }
        } else {
            if let Some((u, shift)) = crate::keycodes::char_to_usage(b as char) {
                if shift {
                    steps.push(MacroStep::KeyDown(0xE1));
                }
                steps.push(MacroStep::KeyTap(u));
                if shift {
                    steps.push(MacroStep::KeyUp(0xE1));
                }
            }
            i += 1;
        }
    }
    Macro {
        name,
        steps,
        trigger: MacroTrigger::Once,
    }
}

// ------------------------------------------------------------------ ATK / Pulsar key shortcut slots
/// Encode a shortcut (≤ 10 events, no delays) for the ATK/Pulsar EEPROM layout:
/// `[count, (type, lo, hi) × count, checksum]`, type bit7 = press, bit6 = release,
/// low bits 0 = modifier mask, 1 = keyboard usage, 2 = consumer usage.
pub fn encode_atk_shortcut(m: &Macro) -> Result<Vec<u8>> {
    let mut ev: Vec<[u8; 3]> = Vec::new();
    let modbit = |k: u8| {
        if (0xE0..=0xE7).contains(&k) {
            Some(1u8 << (k - 0xE0))
        } else {
            None
        }
    };
    for s in m.flatten(64) {
        match s {
            MacroStep::KeyDown(k) => ev.push(match modbit(k) {
                Some(b) => [0x80, b, 0],
                None => [0x81, k, 0],
            }),
            MacroStep::KeyUp(k) => ev.push(match modbit(k) {
                Some(b) => [0x40, b, 0],
                None => [0x41, k, 0],
            }),
            MacroStep::KeyTap(k) => {
                let (d, u) = match modbit(k) {
                    Some(b) => ([0x80, b, 0], [0x40, b, 0]),
                    None => ([0x81, k, 0], [0x41, k, 0]),
                };
                ev.push(d);
                ev.push(u);
            }
            MacroStep::Delay(_) => {}
            _ => {
                return Err(anyhow!(crate::tr!(
                    "les raccourcis embarqués ATK ne gèrent que des touches clavier",
                    "ATK onboard shortcuts only handle keyboard keys"
                )))
            }
        }
    }
    if ev.len() > 10 {
        return Err(anyhow!(crate::tr!(
            "10 évènements maximum dans un raccourci embarqué (actuellement {})",
            "at most 10 events in an onboard shortcut (currently {})",
            ev.len()
        )));
    }
    let mut out = vec![ev.len() as u8];
    for e in ev {
        out.extend(e);
    }
    let sum: u8 = out.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    out.push(0x55u8.wrapping_sub(sum));
    Ok(out)
}

// ------------------------------------------------------------------ uinput playback
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const BTN_LEFT: u16 = 0x110;

fn btn_code(b: MouseButton) -> u16 {
    match b {
        MouseButton::Left => BTN_LEFT,
        MouseButton::Right => BTN_LEFT + 1,
        MouseButton::Middle => BTN_LEFT + 2,
        MouseButton::Back => BTN_LEFT + 3,
        MouseButton::Forward => BTN_LEFT + 4,
    }
}

#[repr(C)]
struct InputEvent {
    time: libc::timeval,
    kind: u16,
    code: u16,
    value: i32,
}

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

// ioctl numbers (asm-generic): _IOW('U', n, int) etc.
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

/// Virtual keyboard+mouse used to replay macros in software.
pub struct VirtualInput {
    fd: libc::c_int,
}

impl VirtualInput {
    pub fn new() -> Result<Self> {
        let path = std::ffi::CString::new("/dev/uinput").unwrap();
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_NONBLOCK) };
        if fd < 0 {
            return Err(anyhow!(crate::tr!(
                "/dev/uinput inaccessible : installez les règles udev avec l'option « macros logicielles »",
                "/dev/uinput not accessible: install the udev rules with the “software macros” option"
            )));
        }
        unsafe {
            libc::ioctl(fd, UI_SET_EVBIT, EV_KEY as libc::c_int);
            libc::ioctl(fd, UI_SET_EVBIT, EV_SYN as libc::c_int);
            for k in 1..=248 {
                libc::ioctl(fd, UI_SET_KEYBIT, k as libc::c_int);
            }
            for k in BTN_LEFT..BTN_LEFT + 5 {
                libc::ioctl(fd, UI_SET_KEYBIT, k as libc::c_int);
            }
            let mut setup = UinputSetup {
                id: InputId {
                    bustype: 0x03,
                    vendor: 0x1209,
                    product: 0x4d4b,
                    version: 1,
                },
                name: [0; 80],
                ff_effects_max: 0,
            };
            let n = b"OpenMKey virtual input";
            setup.name[..n.len()].copy_from_slice(n);
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 || libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                libc::close(fd);
                return Err(anyhow!(crate::tr!(
                    "création du périphérique uinput impossible",
                    "cannot create the uinput device"
                )));
            }
        }
        std::thread::sleep(Duration::from_millis(150));
        Ok(Self { fd })
    }

    fn emit(&self, kind: u16, code: u16, value: i32) {
        let ev = InputEvent {
            time: libc::timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            kind,
            code,
            value,
        };
        unsafe {
            libc::write(
                self.fd,
                &ev as *const _ as *const libc::c_void,
                std::mem::size_of::<InputEvent>(),
            );
        }
    }

    fn key(&self, code: u16, down: bool) {
        self.emit(EV_KEY, code, down as i32);
        self.emit(EV_SYN, 0, 0);
    }

    /// Play a macro; returns early if `stop` becomes true.
    pub fn play(&self, m: &Macro, stop: &Arc<AtomicBool>) -> Result<()> {
        let steps = m.flatten(10_000);
        for s in steps {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            match s {
                MacroStep::KeyDown(k) => self.key(usage(k)?, true),
                MacroStep::KeyUp(k) => self.key(usage(k)?, false),
                MacroStep::KeyTap(k) => {
                    let c = usage(k)?;
                    self.key(c, true);
                    std::thread::sleep(Duration::from_millis(8));
                    self.key(c, false);
                }
                MacroStep::MouseDown(b) => self.key(btn_code(b), true),
                MacroStep::MouseUp(b) => self.key(btn_code(b), false),
                MacroStep::MouseClick(b) => {
                    self.key(btn_code(b), true);
                    std::thread::sleep(Duration::from_millis(8));
                    self.key(btn_code(b), false);
                }
                MacroStep::Delay(ms) => std::thread::sleep(Duration::from_millis(ms as u64)),
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
}

fn usage(k: u8) -> Result<u16> {
    crate::keycodes::usage_to_evdev(k).ok_or_else(|| {
        anyhow!(crate::tr!(
            "touche HID 0x{:02X} sans équivalent evdev",
            "HID key 0x{:02X} has no evdev equivalent",
            k
        ))
    })
}

impl Drop for VirtualInput {
    fn drop(&mut self) {
        unsafe {
            libc::ioctl(self.fd, UI_DEV_DESTROY);
            libc::close(self.fd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atk_ctrl_a_matches_reference() {
        // Reference bytes from python-pulsar-mouse-tool (Ctrl+A).
        let m = Macro {
            name: "x".into(),
            steps: vec![
                MacroStep::KeyDown(0xE0),
                MacroStep::KeyDown(0x04),
                MacroStep::KeyUp(0xE0),
                MacroStep::KeyUp(0x04),
            ],
            trigger: MacroTrigger::Once,
        };
        assert_eq!(
            encode_atk_shortcut(&m).unwrap(),
            vec![
                0x04, 0x80, 0x01, 0x00, 0x81, 0x04, 0x00, 0x40, 0x01, 0x00, 0x41, 0x04, 0x00, 0xC5
            ]
        );
    }
    #[test]
    fn via_roundtrip() {
        let m = Macro {
            name: "m".into(),
            steps: vec![
                MacroStep::LoopStart(2),
                MacroStep::KeyTap(0x04),
                MacroStep::Delay(50),
                MacroStep::LoopEnd,
            ],
            trigger: MacroTrigger::Once,
        };
        let enc = encode_via(&m);
        let dec = decode_via(&enc, "m".into());
        assert_eq!(dec.steps.len(), 4);
        assert_eq!(dec.steps[1], MacroStep::Delay(50));
    }
}

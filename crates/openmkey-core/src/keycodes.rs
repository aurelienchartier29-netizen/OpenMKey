//! HID usage names, consumer (media) usages and QMK/VIA 16-bit keycodes (protocol v12+ numbering).

pub fn hid_usage_name(u: u8) -> &'static str {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    const DIGITS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
    const F: [&str; 12] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    const F2: [&str; 12] = [
        "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    ];
    match u {
        0x00 => "—",
        0x01 => "▽",
        0x04..=0x1D => LETTERS[(u - 0x04) as usize],
        0x1E..=0x27 => DIGITS[(u - 0x1E) as usize],
        0x28 => crate::tr!("Entrée", "Enter"),
        0x29 => crate::tr!("Échap", "Esc"),
        0x2A => "Retour",
        0x2B => "Tab",
        0x2C => "Espace",
        0x2D => "-",
        0x2E => "=",
        0x2F => "[",
        0x30 => "]",
        0x31 => "\\",
        0x32 => "#",
        0x33 => ";",
        0x34 => "'",
        0x35 => "`",
        0x36 => ",",
        0x37 => ".",
        0x38 => "/",
        0x39 => "Verr.Maj",
        0x3A..=0x45 => F[(u - 0x3A) as usize],
        0x46 => "Impr",
        0x47 => crate::tr!("Arrêt défil", "Scroll Lock"),
        0x48 => "Pause",
        0x49 => "Inser",
        0x4A => crate::tr!("Début", "Home"),
        0x4B => "Pg↑",
        0x4C => "Suppr",
        0x4D => "Fin",
        0x4E => "Pg↓",
        0x4F => "→",
        0x50 => "←",
        0x51 => "↓",
        0x52 => "↑",
        0x53 => "Verr.Num",
        0x54 => "Num /",
        0x55 => "Num *",
        0x56 => "Num -",
        0x57 => "Num +",
        0x58 => crate::tr!("Num Entrée", "Num Enter"),
        0x59..=0x61 => [
            "Num 1", "Num 2", "Num 3", "Num 4", "Num 5", "Num 6", "Num 7", "Num 8", "Num 9",
        ][(u - 0x59) as usize],
        0x62 => "Num 0",
        0x63 => "Num .",
        0x64 => "<>",
        0x65 => "Menu",
        0x68..=0x73 => F2[(u - 0x68) as usize],
        0xE0 => "Ctrl G",
        0xE1 => "Maj G",
        0xE2 => "Alt G",
        0xE3 => "Super G",
        0xE4 => "Ctrl D",
        0xE5 => "Maj D",
        0xE6 => "AltGr",
        0xE7 => "Super D",
        _ => "?",
    }
}

pub fn modifiers_label(m: u8) -> String {
    let mut s = String::new();
    let names = [
        "Ctrl+", "Maj+", "Alt+", "Super+", "Ctrl D+", "Maj D+", "AltGr+", "Super D+",
    ];
    for (i, n) in names.iter().enumerate() {
        if m & (1 << i) != 0 {
            s.push_str(n);
        }
    }
    s
}

pub fn consumer_name(u: u16) -> &'static str {
    match u {
        0x00B5 => "Piste suivante",
        0x00B6 => crate::tr!("Piste précédente", "Previous track"),
        0x00B7 => "Stop",
        0x00CD => "Lecture/Pause",
        0x00E2 => "Muet",
        0x00E9 => "Volume +",
        0x00EA => "Volume −",
        0x006F => crate::tr!("Luminosité +", "Brightness +"),
        0x0070 => crate::tr!("Luminosité −", "Brightness −"),
        0x0183 => crate::tr!("Lecteur média", "Media player"),
        0x018A => "Courriel",
        0x0192 => "Calculatrice",
        0x0194 => "Explorateur",
        0x0221 => "Recherche",
        0x0223 => "Accueil web",
        0x0224 => crate::tr!("Page précédente", "Browser back"),
        0x0225 => "Page suivante",
        0x0226 => crate::tr!("Arrêter", "Stop"),
        0x0227 => "Actualiser",
        0x022A => "Favoris",
        _ => crate::tr!("Média", "Media"),
    }
}

/// Map a character typed in the UI to a HID usage + shift flag (US layout reference).
pub fn char_to_usage(c: char) -> Option<(u8, bool)> {
    Some(match c {
        'a'..='z' => (0x04 + (c as u8 - b'a'), false),
        'A'..='Z' => (0x04 + (c as u8 - b'A'), true),
        '1'..='9' => (0x1E + (c as u8 - b'1'), false),
        '0' => (0x27, false),
        '\n' | '\r' => (0x28, false),
        '\u{1b}' => (0x29, false),
        '\u{8}' => (0x2A, false),
        '\t' => (0x2B, false),
        ' ' => (0x2C, false),
        '-' => (0x2D, false),
        '_' => (0x2D, true),
        '=' => (0x2E, false),
        '+' => (0x2E, true),
        '[' => (0x2F, false),
        ']' => (0x30, false),
        ';' => (0x33, false),
        ':' => (0x33, true),
        '\'' => (0x34, false),
        '"' => (0x34, true),
        ',' => (0x36, false),
        '.' => (0x37, false),
        '/' => (0x38, false),
        '?' => (0x38, true),
        '!' => (0x1E, true),
        '@' => (0x1F, true),
        _ => return None,
    })
}

/// HID usage → Linux input event code (KEY_*), used for uinput playback.
pub fn usage_to_evdev(u: u8) -> Option<u16> {
    // Table from the kernel's hid-input.c `hid_keyboard[]`.
    const T: &[u8] = &[
        0, 0, 0, 0, 30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20,
        22, 47, 17, 45, 21, 44, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 28, 1, 14, 15, 57, 12, 13, 26, 27,
        43, 43, 39, 40, 41, 51, 52, 53, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88, 99, 70,
        119, 110, 102, 104, 111, 107, 109, 106, 105, 108, 103, 69, 98, 55, 74, 78, 96, 79, 80, 81,
        75, 76, 77, 71, 72, 73, 82, 83, 86, 127, 116, 117, 183, 184, 185, 186, 187, 188, 189, 190,
        191, 192, 193, 194, 134, 138, 130, 132, 128, 129, 131, 137, 133, 135, 136, 113, 115, 114,
        0, 0, 0, 121, 0, 89, 93, 124, 92, 94, 95, 0, 0, 0, 122, 123, 90, 91, 85, 0, 0, 0, 0, 0, 0,
        0, 111, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    match u {
        0xE0 => Some(29),
        0xE1 => Some(42),
        0xE2 => Some(56),
        0xE3 => Some(125),
        0xE4 => Some(97),
        0xE5 => Some(54),
        0xE6 => Some(100),
        0xE7 => Some(126),
        _ => T
            .get(u as usize)
            .copied()
            .filter(|v| *v != 0)
            .map(|v| v as u16),
    }
}

// ---------------------------------------------------------------- QMK keycodes (v12 / QMK ≥ 0.19)
pub const QK_MODS: u16 = 0x0100;
pub const QK_MOD_TAP: u16 = 0x2000;
pub const QK_LAYER_TAP: u16 = 0x4000;
pub const QK_TO: u16 = 0x5200;
pub const QK_MOMENTARY: u16 = 0x5220;
pub const QK_DEF_LAYER: u16 = 0x5240;
pub const QK_TOGGLE_LAYER: u16 = 0x5260;
pub const QK_ONE_SHOT_LAYER: u16 = 0x5280;
pub const QK_LAYER_TAP_TOGGLE: u16 = 0x52C0;
pub const QK_MACRO: u16 = 0x7700;
pub const QK_KB: u16 = 0x7E00;
pub const QK_USER: u16 = 0x7E40;

pub fn qmk_name(code: u16) -> String {
    match code {
        0x0000 => "—".into(),
        0x0001 => "▽".into(),
        0x0002..=0x00FF => {
            if let Some(n) = qmk_basic_extra(code as u8) {
                n.into()
            } else {
                hid_usage_name(code as u8).into()
            }
        }
        0x0100..=0x1FFF => {
            let mods = ((code >> 8) & 0x1F) as u8;
            format!("{}{}", qmk_mods_label(mods), hid_usage_name(code as u8))
        }
        0x2000..=0x3FFF => {
            let mods = ((code >> 8) & 0x1F) as u8;
            format!(
                "MT({},{})",
                qmk_mods_label(mods).trim_end_matches('+'),
                hid_usage_name(code as u8)
            )
        }
        0x4000..=0x4FFF => format!("LT{}({})", (code >> 8) & 0x0F, hid_usage_name(code as u8)),
        0x5200..=0x521F => format!("TO({})", code & 0x1F),
        0x5220..=0x523F => format!("MO({})", code & 0x1F),
        0x5240..=0x525F => format!("DF({})", code & 0x1F),
        0x5260..=0x527F => format!("TG({})", code & 0x1F),
        0x5280..=0x529F => format!("OSL({})", code & 0x1F),
        0x52C0..=0x52DF => format!("TT({})", code & 0x1F),
        0x7700..=0x777F => format!("M{}", code & 0x7F),
        0x7C00 => "Boot".into(),
        0x7E00..=0x7E3F => format!("KB{}", code & 0x3F),
        0x7E40..=0x7E7F => format!("USER{}", code & 0x3F),
        0x7800..=0x78FF => qmk_lighting(code).into(),
        _ => format!("0x{code:04X}"),
    }
}

fn qmk_mods_label(m: u8) -> String {
    // QMK packs right-hand flag in bit4 and Ctrl/Shift/Alt/GUI in bits 0..3.
    let right = m & 0x10 != 0;
    let mut s = String::new();
    for (i, n) in ["Ctrl", "Maj", "Alt", "Super"].iter().enumerate() {
        if m & (1 << i) != 0 {
            s.push_str(n);
            if right {
                s.push('D');
            }
            s.push('+');
        }
    }
    s
}

fn qmk_basic_extra(u: u8) -> Option<&'static str> {
    Some(match u {
        0xA5 => "Power",
        0xA8 => "Muet",
        0xA9 => "Vol +",
        0xAA => "Vol −",
        0xAB => "Piste ▶▶",
        0xAC => "Piste ◀◀",
        0xAD => "Stop",
        0xAE => "Lecture",
        0xCD => crate::tr!("Souris ↑", "Mouse ↑"),
        0xCE => crate::tr!("Souris ↓", "Mouse ↓"),
        0xCF => crate::tr!("Souris ←", "Mouse ←"),
        0xD0 => crate::tr!("Souris →", "Mouse →"),
        0xD1 => "Clic 1",
        0xD2 => "Clic 2",
        0xD3 => "Clic 3",
        0xD4 => "Clic 4",
        0xD5 => "Clic 5",
        0xD9 => crate::tr!("Molette ↑", "Wheel ↑"),
        0xDA => crate::tr!("Molette ↓", "Wheel ↓"),
        _ => return None,
    })
}

fn qmk_lighting(code: u16) -> &'static str {
    match code {
        0x7820 => "RGB on/off",
        0x7821 => "RGB mode +",
        0x7822 => "RGB mode −",
        0x7823 => "Teinte +",
        0x7824 => "Teinte −",
        0x7825 => "Sat +",
        0x7826 => "Sat −",
        0x7827 => "Lum +",
        0x7828 => "Lum −",
        0x7829 => "Vitesse +",
        0x782A => "Vitesse −",
        _ => crate::tr!("Éclairage", "Lighting"),
    }
}

/// Keycodes offered by the key picker, grouped by category.
pub fn qmk_picker() -> Vec<(&'static str, Vec<u16>)> {
    let mut letters: Vec<u16> = (0x04..=0x1D).collect();
    letters.extend(0x1E..=0x27);
    let mut special: Vec<u16> = (0x28..=0x38).collect();
    special.extend([
        0x39, 0x64, 0x65, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51,
        0x52,
    ]);
    let mut fkeys: Vec<u16> = (0x3A..=0x45).collect();
    fkeys.extend(0x68..=0x73);
    let mods: Vec<u16> = (0xE0..=0xE7).collect();
    let numpad: Vec<u16> = (0x53..=0x63).collect();
    let media = vec![0xA8, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD, 0xAE, 0xA5];
    let mouse = vec![
        0xCD, 0xCE, 0xCF, 0xD0, 0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD9, 0xDA,
    ];
    let mut layers = Vec::new();
    for l in 0..4u16 {
        layers.push(QK_MOMENTARY | l);
    }
    for l in 0..4u16 {
        layers.push(QK_TOGGLE_LAYER | l);
    }
    for l in 0..4u16 {
        layers.push(QK_TO | l);
    }
    layers.push(QK_ONE_SHOT_LAYER | 1);
    layers.push(QK_LAYER_TAP_TOGGLE | 1);
    // No lighting group: RGB keycodes (0x7820…) stay readable in existing keymaps, but OpenMKey
    // does not offer them, lighting belongs to TuxRGB.
    let macros: Vec<u16> = (0..16).map(|i| QK_MACRO | i).collect();
    vec![
        (
            crate::tr!("Lettres & chiffres", "Letters & digits"),
            letters,
        ),
        (crate::tr!("Spéciales", "Special"), special),
        (crate::tr!("Fonctions", "Functions"), fkeys),
        (crate::tr!("Modificateurs", "Modifiers"), mods),
        (crate::tr!("Pavé num.", "Numpad"), numpad),
        (crate::tr!("Média", "Media"), media),
        (crate::tr!("Souris", "Mouse"), mouse),
        (crate::tr!("Couches", "Layers"), layers),
        ("Macros", macros),
        (
            crate::tr!("Système", "System"),
            vec![0x0000, 0x0001, 0x7C00],
        ),
    ]
}

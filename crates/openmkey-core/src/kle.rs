//! Minimal keyboard-layout-editor (KLE) parser for VIA / Vial definitions.
//!
//! VIA puts the switch-matrix position `"row,col"` in the first legend of each key and
//! layout options `"group,choice"` in legend index 3. Rotation is ignored.

use crate::model::{KeyPos, KeyboardLayout};
use serde_json::Value;

pub fn parse_via_definition(def: &Value) -> Option<(KeyboardLayout, u8, u8)> {
    let rows = def.pointer("/matrix/rows")?.as_u64()? as u8;
    let cols = def.pointer("/matrix/cols")?.as_u64()? as u8;
    let keymap = def.pointer("/layouts/keymap")?;
    let mut layout = parse_kle(keymap);
    layout.name = def
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(crate::tr!("Clavier", "Keyboard"))
        .to_string();
    if layout.keys.is_empty() {
        layout = KeyboardLayout::grid(rows, cols);
    }
    Some((layout, rows, cols))
}

pub fn parse_kle(v: &Value) -> KeyboardLayout {
    let mut keys = Vec::new();
    let (mut y, mut maxx, mut maxy) = (0f32, 0f32, 0f32);
    let Some(rows) = v.as_array() else {
        return KeyboardLayout::default();
    };
    for row in rows {
        let Some(items) = row.as_array() else {
            continue;
        };
        let mut x = 0f32;
        let (mut w, mut h) = (1f32, 1f32);
        let mut decal = false;
        for it in items {
            match it {
                Value::Object(o) => {
                    if let Some(dx) = o.get("x").and_then(|v| v.as_f64()) {
                        x += dx as f32;
                    }
                    if let Some(dy) = o.get("y").and_then(|v| v.as_f64()) {
                        y += dy as f32;
                    }
                    if let Some(v) = o.get("w").and_then(|v| v.as_f64()) {
                        w = v as f32;
                    }
                    if let Some(v) = o.get("h").and_then(|v| v.as_f64()) {
                        h = v as f32;
                    }
                    if let Some(v) = o.get("d").and_then(|v| v.as_bool()) {
                        decal = v;
                    }
                }
                Value::String(label) => {
                    let legends: Vec<&str> = label.split('\n').collect();
                    let pos = legends.first().copied().unwrap_or("");
                    let option = legends.get(3).copied().unwrap_or("");
                    let keep_option = option.is_empty()
                        || option
                            .split(',')
                            .nth(1)
                            .map(|c| c.trim() == "0")
                            .unwrap_or(true);
                    if !decal && keep_option {
                        if let Some((r, c)) = pos.split_once(',') {
                            if let (Ok(r), Ok(c)) = (r.trim().parse::<u8>(), c.trim().parse::<u8>())
                            {
                                keys.push(KeyPos {
                                    row: r,
                                    col: c,
                                    x,
                                    y,
                                    w,
                                    h,
                                });
                                maxx = maxx.max(x + w);
                                maxy = maxy.max(y + h);
                            }
                        }
                    }
                    x += w;
                    w = 1.0;
                    h = 1.0;
                    decal = false;
                }
                _ => {}
            }
        }
        y += 1.0;
    }
    KeyboardLayout {
        name: String::new(),
        keys,
        width: maxx,
        height: maxy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_board() {
        let v: Value = serde_json::from_str(
            r#"[["0,0","0,1",{"w":2},"0,2"],[{"x":0.5},"1,0","1,1\n\n\n0,1"]]"#,
        )
        .unwrap();
        let l = parse_kle(&v);
        assert_eq!(l.keys.len(), 4);
        assert_eq!(l.keys[2].w, 2.0);
        assert_eq!(l.width, 4.0);
        assert_eq!(l.keys[3].x, 0.5);
    }
}

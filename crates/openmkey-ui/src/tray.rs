//! System tray icon (StatusNotifierItem over D-Bus: KDE, GNOME + AppIndicator, XFCE, Hyprland/waybar…).

use ksni::blocking::{Handle, TrayMethods};

static PIXELS: &[u8] = include_bytes!("../../../assets/openmkey-64.rgba");

#[derive(Clone, Debug, Default)]
pub struct TrayDevice {
    pub name: String,
    pub battery: Option<u8>,
    pub charging: bool,
}

pub struct OpenMKeyTray {
    pub devices: Vec<TrayDevice>,
    pub profile: String,
    pub update: Option<String>,
}

fn post(f: fn()) {
    let _ = slint::invoke_from_event_loop(f);
}

impl ksni::Tray for OpenMKeyTray {
    fn id(&self) -> String {
        crate::system::APP_ID.into()
    }
    fn title(&self) -> String {
        "OpenMKey".into()
    }
    fn icon_name(&self) -> String {
        crate::system::APP_ID.into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        // RGBA → ARGB (network byte order)
        let mut data = Vec::with_capacity(PIXELS.len());
        for px in PIXELS.chunks_exact(4) {
            data.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
        }
        vec![ksni::Icon {
            width: 64,
            height: 64,
            data,
        }]
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let lines: Vec<String> = self
            .devices
            .iter()
            .map(|d| match d.battery {
                Some(b) => format!("{} — {b} %{}", d.name, if d.charging { " ⚡" } else { "" }),
                None => d.name.clone(),
            })
            .collect();
        ksni::ToolTip {
            title: "OpenMKey".into(),
            description: lines.join("\n"),
            ..Default::default()
        }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        post(crate::ui::show_window);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let mut v: Vec<ksni::MenuItem<Self>> = vec![StandardItem {
            label: openmkey_core::tr!("Ouvrir OpenMKey", "Open OpenMKey").into(),
            icon_name: crate::system::APP_ID.into(),
            activate: Box::new(|_| post(crate::ui::show_window)),
            ..Default::default()
        }
        .into()];
        if !self.devices.is_empty() {
            v.push(MenuItem::Separator);
            for d in &self.devices {
                let label = match d.battery {
                    Some(b) => format!(
                        "{} · {b} %{}",
                        d.name,
                        if d.charging {
                            openmkey_core::tr!(" (en charge)", " (charging)")
                        } else {
                            ""
                        }
                    ),
                    None => d.name.clone(),
                };
                v.push(
                    StandardItem {
                        label,
                        enabled: false,
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
        if !self.profile.is_empty() {
            v.push(
                StandardItem {
                    label: openmkey_core::tr!(
                        "Profil actif : {}",
                        "Active profile: {}",
                        self.profile
                    ),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
        }
        v.push(MenuItem::Separator);
        if let Some(u) = &self.update {
            v.push(
                StandardItem {
                    label: openmkey_core::tr!(
                        "Mise à jour {} disponible…",
                        "Update {} available…",
                        u
                    ),
                    activate: Box::new(|_| post(crate::ui::show_updates)),
                    ..Default::default()
                }
                .into(),
            );
        }
        v.push(
            StandardItem {
                label: openmkey_core::tr!("Quitter", "Quit").into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|_| post(crate::ui::quit)),
                ..Default::default()
            }
            .into(),
        );
        v
    }
}

pub fn spawn() -> Option<Handle<OpenMKeyTray>> {
    OpenMKeyTray {
        devices: vec![],
        profile: String::new(),
        update: None,
    }
    .spawn()
    .map_err(|e| log::info!("system tray unavailable: {e}"))
    .ok()
}

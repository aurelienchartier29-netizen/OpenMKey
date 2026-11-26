//! Persistent configuration: software profiles, per-application rules, macro library, UI theme.

use crate::macros::Macro;
use crate::model::Setting;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    /// Seed colour (0xRRGGBB) for the dynamic tonal palette.
    pub seed: u32,
    pub dark: bool,
    /// Pure-black surfaces in dark mode (OLED screens).
    pub amoled: bool,
    /// Use the selected device's brand accent as seed.
    pub follow_device: bool,
    /// Follow the desktop (KDE) colour scheme and accent colour.
    pub follow_system: bool,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            seed: 0x6750A4,
            dark: true,
            amoled: false,
            follow_device: false,
            follow_system: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SoftwareProfile {
    pub name: String,
    #[serde(deserialize_with = "lenient_settings")]
    pub settings: Vec<Setting>,
    /// Process names or window classes (case-insensitive) that activate this profile.
    pub apps: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceProfiles {
    pub profiles: Vec<SoftwareProfile>,
    /// Profile applied when no rule matches.
    pub fallback: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeConfig,
    /// Keyed by "vid:pid".
    pub devices: BTreeMap<String, DeviceProfiles>,
    pub macros: Vec<Macro>,
    pub demo_devices: bool,
    pub auto_switch: bool,
    pub prefer_bridges: bool,
    pub udev_uinput: bool,
    /// Probe unknown vendor-defined HID interfaces for the ATK/Pulsar protocol.
    pub aggressive_probe: bool,
    /// First-run setup wizard completed.
    pub onboarded: bool,
    /// Check GitHub releases at start-up and every 12 h.
    pub auto_update_check: bool,
    /// Download and install updates without asking (AppImage only).
    pub auto_update_install: bool,
    /// Keep running (system tray) when the window is closed.
    pub keep_in_background: bool,
    /// When started from the session autostart, stay in the tray.
    pub start_hidden: bool,
    pub reduced_motion: bool,
    /// Unix time of the last successful update check.
    pub last_update_check: u64,
    /// Version the user chose to skip.
    pub skipped_version: Option<String>,
    /// Draw OpenMKey's own title bar (frameless window). Applied when the window is reopened.
    pub custom_titlebar: bool,
    /// "auto" (system language), "fr" or "en".
    pub language: String,
    /// Show the raw HID console (sends arbitrary reports: for protocol work only).
    pub developer_mode: bool,
}

/// Profiles saved by older versions may contain settings that no longer exist (lighting, moved
/// to TuxRGB): skip them instead of discarding the whole configuration.
fn lenient_settings<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Setting>, D::Error> {
    let raw: Vec<serde_json::Value> = Deserialize::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeConfig::default(),
            devices: BTreeMap::new(),
            macros: vec![],
            demo_devices: false,
            auto_switch: true,
            prefer_bridges: true,
            udev_uinput: false,
            aggressive_probe: false,
            onboarded: false,
            auto_update_check: true,
            auto_update_install: false,
            keep_in_background: false,
            start_hidden: true,
            reduced_motion: false,
            last_update_check: 0,
            skipped_version: None,
            custom_titlebar: true,
            language: "auto".into(),
            developer_mode: false,
        }
    }
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("openmkey")
}

impl Config {
    pub fn path() -> PathBuf {
        config_dir().join("config.json")
    }
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| {
                serde_json::from_str(&s)
                    .map_err(|e| log::warn!("config: {e}"))
                    .ok()
            })
            .unwrap_or_default()
    }
    pub fn save(&self) -> anyhow::Result<()> {
        std::fs::create_dir_all(config_dir())?;
        let tmp = Self::path().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, Self::path())?;
        Ok(())
    }
    pub fn device(&mut self, vidpid: &str) -> &mut DeviceProfiles {
        self.devices.entry(vidpid.to_string()).or_default()
    }
}

/// Decide which software profile should be active.
/// Focused application wins; otherwise the first profile whose application is running.
pub fn select_profile<'a>(
    dp: &'a DeviceProfiles,
    focused: Option<&str>,
    running: &HashSet<String>,
) -> Option<&'a SoftwareProfile> {
    let norm = |s: &str| s.trim().to_lowercase();
    if let Some(f) = focused.map(norm) {
        if let Some(p) = dp
            .profiles
            .iter()
            .find(|p| p.apps.iter().any(|a| norm(a) == f))
        {
            return Some(p);
        }
    }
    if let Some(p) = dp
        .profiles
        .iter()
        .find(|p| p.apps.iter().any(|a| running.contains(&norm(a))))
    {
        return Some(p);
    }
    dp.fallback
        .as_ref()
        .and_then(|n| dp.profiles.iter().find(|p| &p.name == n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_profiles_with_lighting_still_load() {
        let json = r#"{"devices":{"373b:1234":{"profiles":[{"name":"Jeu","settings":[
            {"PollingRate":4000},
            {"Lighting":{"zone":0,"effect":"Breathing","color":{"r":1,"g":2,"b":3},"brightness":50,"speed":50}},
            {"Dpi":{"stage":0,"x":800,"y":800}}],"apps":["cs2"]}]}},
            "udev_world_writable":true,"onboarded":true}"#;
        let c: Config = serde_json::from_str(json).unwrap();
        assert!(c.onboarded);
        assert!(c.custom_titlebar, "new options take their defaults");
        let p = &c.devices["373b:1234"].profiles[0];
        assert_eq!(
            p.settings,
            vec![
                Setting::PollingRate(4000),
                Setting::Dpi {
                    stage: 0,
                    x: 800,
                    y: 800
                }
            ]
        );
    }
}

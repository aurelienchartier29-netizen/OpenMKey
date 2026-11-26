//! Protocol drivers, ordered by priority by [`build`].

pub mod atk;
pub mod demo;
pub mod generic;
pub mod hidpp;
#[cfg(feature = "dbus")]
pub mod openrazer;
#[cfg(feature = "dbus")]
pub mod ratbag;
pub mod razer;
pub mod via;

use crate::device::Driver;
use crate::manager::ProbeOptions;

/// Driver chain. Bridges (ratbagd / OpenRazer daemon) go first when preferred, because
/// they already own the devices and expose more features (onboard profiles, LEDs).
pub fn build(opts: &ProbeOptions) -> Vec<Box<dyn Driver>> {
    let mut v: Vec<Box<dyn Driver>> = vec![Box::new(demo::DemoDriver), Box::new(atk::AtkDriver)];
    #[cfg(feature = "dbus")]
    if opts.prefer_bridges {
        v.push(Box::new(openrazer::OpenRazerDriver::new()));
        v.push(Box::new(ratbag::RatbagDriver::new()));
    }
    v.push(Box::new(hidpp::HidppDriver));
    v.push(Box::new(razer::RazerDriver));
    v.push(Box::new(via::ViaDriver));
    #[cfg(feature = "dbus")]
    if !opts.prefer_bridges {
        v.push(Box::new(openrazer::OpenRazerDriver::new()));
        v.push(Box::new(ratbag::RatbagDriver::new()));
    }
    v.push(Box::new(generic::GenericDriver));
    v
}

/// Human-readable list for the "À propos" page.
pub fn catalogue() -> Vec<(&'static str, &'static str, &'static str)> {
    use crate::tr;
    vec![
        (
            "ATK · VXE · VGN · Pulsar · Kysona",
            tr!("Natif (rétro-ingénierie)", "Native (reverse engineered)"),
            tr!(
                "DPI X/Y + couleurs des paliers, 8K, LOD, Motion Sync, Ripple, Angle Snapping, mode capteur, anti-rebond, veille, boutons, profils, batterie",
                "X/Y DPI + stage colours, 8K, LOD, Motion Sync, Ripple, Angle Snapping, sensor mode, debounce, sleep, buttons, profiles, battery"
            ),
        ),
        (
            "Logitech (HID++ 2.0)",
            tr!("Natif (spécification publique)", "Native (public specification)"),
            tr!("DPI, polling jusqu'à 8K, batterie, nom/firmware", "DPI, polling up to 8K, battery, name/firmware"),
        ),
        (
            "Razer",
            tr!("Natif (doc OpenRazer) ou démon OpenRazer", "Native (OpenRazer docs) or OpenRazer daemon"),
            tr!("Paliers DPI X/Y, HyperPolling 8K, veille, batterie", "X/Y DPI stages, 8K HyperPolling, sleep, battery"),
        ),
        (
            "QMK · VIA · Vial · Keychron",
            tr!("Natif (protocole ouvert)", "Native (open protocol)"),
            tr!(
                "Remappage par couches, macros embarquées, définition Vial embarquée",
                "Per-layer remapping, onboard macros, embedded Vial definition"
            ),
        ),
        (
            "libratbag : SteelSeries, Glorious, Roccat, ASUS, Logitech…",
            tr!("Passerelle ratbagd (D-Bus)", "ratbagd bridge (D-Bus)"),
            tr!("Paliers DPI, polling, boutons, anti-rebond, profils embarqués", "DPI stages, polling, buttons, debounce, onboard profiles"),
        ),
        (
            tr!("Autres HID (Lamzu, Endgame Gear, …)", "Other HID (Lamzu, Endgame Gear, …)"),
            tr!("Lecture seule", "Read-only"),
            tr!("Identification et descripteur de rapports", "Identification and report descriptor"),
        ),
    ]
}

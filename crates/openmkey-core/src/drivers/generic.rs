//! Fallback for recognised-but-unsupported peripherals: identity + raw HID console,
//! so the protocol can be reverse engineered from OpenMKey itself.

use crate::device::{Device, RawAccess};
use crate::hid::{HidHandle, HidInterface};
use crate::manager::ProbeContext;
use crate::model::*;
use crate::registry;
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub struct GenericDriver;

impl crate::device::Driver for GenericDriver {
    fn id(&self) -> &'static str {
        "generic"
    }
    fn name(&self) -> &'static str {
        "Generic HID"
    }
    fn probe(&mut self, ctx: &mut ProbeContext) -> Vec<Box<dyn Device>> {
        // Group interfaces by (vid, pid).
        let mut groups: BTreeMap<(u16, u16), Vec<HidInterface>> = BTreeMap::new();
        for i in ctx.unclaimed() {
            groups.entry((i.vid, i.pid)).or_default().push(i.clone());
        }
        let mut out: Vec<Box<dyn Device>> = Vec::new();
        for ((vid, pid), ifaces) in groups {
            let known = registry::vendor(vid).is_some();
            let has_vendor = ifaces.iter().any(|i| i.is_vendor());
            let kind = if ifaces.iter().any(|i| i.is_mouse()) {
                DeviceKind::Mouse
            } else if ifaces.iter().any(|i| i.is_keyboard()) {
                DeviceKind::Keyboard
            } else if registry::model(vid, pid)
                .map(|m| m.kind == DeviceKind::Receiver)
                .unwrap_or(false)
            {
                DeviceKind::Receiver
            } else {
                continue;
            };
            if !(known || has_vendor) || vid == 0 {
                continue;
            }
            let primary = ifaces
                .iter()
                .find(|i| i.is_vendor())
                .unwrap_or(&ifaces[0])
                .clone();
            let handle = HidHandle::open(ctx.api, &primary).ok();
            let model = registry::model(vid, pid);
            let mut notes = vec![];
            if handle.is_none() {
                notes.push(
                    crate::tr!(
                        "Accès hidraw refusé : installez les règles udev (Paramètres).",
                        "hidraw access denied: install the udev rules (Settings)."
                    )
                    .into(),
                );
            }
            let hint = registry::hint(vid, pid);
            notes.push(match hint {
                registry::DriverHint::Ratbag => crate::tr!("Pris en charge par libratbag : installez et démarrez ratbagd pour le configurer.", "Supported by libratbag: install and start ratbagd to configure it.").into(),
                registry::DriverHint::Razer => crate::tr!("Appareil Razer : protocole natif non reconnu, essayez le démon OpenRazer.", "Razer device: native protocol not recognised, try the OpenRazer daemon.").into(),
                registry::DriverHint::HidPP => crate::tr!("Récepteur Logitech : allumez la souris, la détection est relancée automatiquement.", "Logitech receiver: turn the mouse on, detection runs again automatically.").into(),
                _ => crate::tr!("Protocole propriétaire inconnu : pas de réglage possible pour l'instant.", "Unknown vendor protocol: no setting available yet.").into(),
            });
            let reports: Vec<String> = handle
                .as_ref()
                .and_then(|h| h.report_descriptor())
                .map(|d| {
                    crate::hid::descriptor_reports(&d)
                        .into_iter()
                        .map(|(id, k, sz)| format!("0x{id:02X} {k} {sz} o"))
                        .collect()
                })
                .unwrap_or_default();
            if !reports.is_empty() {
                notes.push(format!(
                    "Rapports (interface {}, page 0x{:04X}) : {}",
                    primary.interface,
                    primary.usage_page,
                    reports.join(", ")
                ));
            }
            ctx.claim(vid, pid);
            out.push(Box::new(GenericDevice {
                info: DeviceInfo {
                    id: format!("generic:{}", primary.path),
                    name: model
                        .map(registry::display_name)
                        .or_else(|| (!primary.product.is_empty()).then(|| primary.product.clone()))
                        .unwrap_or_else(|| {
                            crate::tr!(
                                "Périphérique {:04x}:{:04x}",
                                "Device {:04x}:{:04x}",
                                vid,
                                pid
                            )
                        }),
                    vendor: if primary.manufacturer.is_empty() {
                        registry::vendor_name(vid)
                    } else {
                        primary.manufacturer.clone()
                    },
                    vid,
                    pid,
                    kind,
                    connection: if primary.bus == crate::hid::Bus::Bluetooth {
                        Connection::Bluetooth
                    } else {
                        Connection::Usb
                    },
                    driver: crate::tr!("HID générique", "Generic HID").into(),
                    support: SupportLevel::ReadOnly,
                    firmware: Some(format!("bcdDevice {:04x}", primary.release)),
                    serial: (!primary.serial.is_empty()).then(|| primary.serial.clone()),
                    path: Some(primary.path.clone()),
                    notes,
                },
                caps: Capabilities {
                    raw_hid: handle.is_some(),
                    ..Default::default()
                },
                handle,
                expires: (hint == registry::DriverHint::HidPP)
                    .then(|| Instant::now() + Duration::from_secs(12)),
            }));
        }
        out
    }
}

pub struct GenericDevice {
    info: DeviceInfo,
    caps: Capabilities,
    handle: Option<HidHandle>,
    expires: Option<Instant>,
}

impl Device for GenericDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    fn read_state(&mut self) -> Result<DeviceState> {
        Ok(DeviceState::default())
    }
    fn apply(&mut self, s: &Setting) -> Result<()> {
        bail!(crate::tr!(
            "{} : périphérique en lecture seule",
            "{}: read-only device",
            s.describe()
        ))
    }
    fn raw_access(&mut self) -> Option<&mut dyn RawAccess> {
        self.handle.as_mut().map(|h| h as &mut dyn RawAccess)
    }
    fn is_alive(&mut self) -> bool {
        self.expires.map(|e| Instant::now() < e).unwrap_or(true)
    }
    fn release(&mut self) {
        if let Some(h) = &self.handle {
            h.release();
        }
    }
}

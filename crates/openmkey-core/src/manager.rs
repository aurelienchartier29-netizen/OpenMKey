//! Enumeration, driver probing, hot-plug tracking.

use crate::device::{Device, Driver};
use crate::hid::{self, HidInterface};
use hidapi::HidApi;
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeOptions {
    pub demo: bool,
    pub prefer_bridges: bool,
    pub aggressive: bool,
}

pub struct ProbeContext<'a> {
    pub api: &'a HidApi,
    pub interfaces: &'a [HidInterface],
    pub options: &'a ProbeOptions,
    claimed: &'a mut HashSet<(u16, u16)>,
    taken: &'a HashSet<String>,
}

impl<'a> ProbeContext<'a> {
    pub fn unclaimed(&self) -> impl Iterator<Item = &HidInterface> + '_ {
        self.interfaces
            .iter()
            .filter(move |i| !self.claimed.contains(&(i.vid, i.pid)))
    }
    pub fn is_claimed(&self, vid: u16, pid: u16) -> bool {
        self.claimed.contains(&(vid, pid))
    }
    pub fn claim(&mut self, vid: u16, pid: u16) {
        self.claimed.insert((vid, pid));
    }
    pub fn is_taken_id(&self, id: &str) -> bool {
        self.taken.contains(id)
    }
}

pub struct DeviceManager {
    api: Option<HidApi>,
    drivers: Vec<Box<dyn Driver>>,
    pub devices: Vec<Box<dyn Device>>,
    pub options: ProbeOptions,
    pub interfaces: Vec<HidInterface>,
    pub hid_error: Option<String>,
}

impl DeviceManager {
    pub fn new(options: ProbeOptions) -> Self {
        let (api, hid_error) = match HidApi::new() {
            Ok(a) => (Some(a), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Self {
            api,
            drivers: crate::drivers::build(&options),
            devices: vec![],
            options,
            interfaces: vec![],
            hid_error,
        }
    }

    pub fn set_options(&mut self, options: ProbeOptions) {
        if options != self.options {
            if !options.demo {
                self.devices
                    .retain(|d| d.info().support != crate::model::SupportLevel::Demo);
            }
            if options.prefer_bridges != self.options.prefer_bridges {
                self.devices.clear();
            }
            self.drivers = crate::drivers::build(&options);
            self.options = options;
        }
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Box<dyn Device>> {
        self.devices.iter_mut().find(|d| d.info().id == id)
    }

    /// Re-enumerate; returns true when the device list changed.
    pub fn refresh(&mut self) -> bool {
        let Self {
            api,
            drivers,
            devices,
            options,
            interfaces,
            ..
        } = self;
        let before: Vec<String> = devices.iter().map(|d| d.info().id.clone()).collect();
        let Some(a) = api.as_mut() else {
            interfaces.clear();
            return false;
        };
        *interfaces = hid::enumerate(a);
        let api_ref: &HidApi = a;
        let paths: HashSet<&str> = interfaces.iter().map(|i| i.path.as_str()).collect();
        devices.retain_mut(|d| {
            let present = d
                .info()
                .path
                .as_deref()
                .map(|p| paths.contains(p))
                .unwrap_or(true);
            present && d.is_alive()
        });
        let used_paths: HashSet<String> = devices
            .iter()
            .filter_map(|d| d.info().path.clone())
            .collect();
        let mut claimed: HashSet<(u16, u16)> = devices
            .iter()
            .map(|d| (d.info().vid, d.info().pid))
            .collect();
        for i in interfaces.iter() {
            if used_paths.contains(&i.path) {
                claimed.insert((i.vid, i.pid));
            }
        }
        let mut taken: HashSet<String> = devices.iter().map(|d| d.info().id.clone()).collect();
        for drv in drivers.iter_mut() {
            let new = {
                let mut ctx = ProbeContext {
                    api: api_ref,
                    interfaces,
                    options,
                    claimed: &mut claimed,
                    taken: &taken,
                };
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drv.probe(&mut ctx)))
                    .unwrap_or_else(|_| {
                        log::error!("driver {} panicked during probe", drv.id());
                        vec![]
                    })
            };
            for d in new {
                if taken.insert(d.info().id.clone()) {
                    log::info!(
                        "+ {} [{}] via {}",
                        d.info().name,
                        d.info().vidpid(),
                        drv.id()
                    );
                    devices.push(d);
                }
            }
        }
        // Stable order: configurable first, then by name.
        devices.sort_by_key(|d| {
            let i = d.info();
            (
                i.support == crate::model::SupportLevel::ReadOnly,
                i.kind != crate::model::DeviceKind::Mouse,
                i.name.clone(),
            )
        });
        for d in devices.iter_mut() {
            d.release();
        }
        let after: Vec<String> = devices.iter().map(|d| d.info().id.clone()).collect();
        before != after
    }

    /// Close every hidraw node (called after each burst of commands).
    pub fn release_all(&mut self) {
        for d in self.devices.iter_mut() {
            d.release();
        }
    }
}

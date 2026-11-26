//! Abstraction traits implemented by every driver.

use crate::macros::Macro;
use crate::model::*;
use anyhow::Result;

/// Kind of raw report for the reverse-engineering console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKind {
    Output,
    Feature,
    GetFeature,
    Read,
}

/// Low-level access used by the HID console.
pub trait RawAccess {
    /// Send `data` (first byte = report ID) and return any bytes read back.
    fn raw(&mut self, kind: RawKind, data: &[u8], read_len: usize) -> Result<Vec<u8>>;
}

/// Base trait: every configurable peripheral.
pub trait Device: Send {
    fn info(&self) -> &DeviceInfo;
    fn capabilities(&self) -> &Capabilities;
    /// Read the full current configuration from the device.
    fn read_state(&mut self) -> Result<DeviceState>;
    /// Apply one change. Drivers should write it to the device immediately.
    fn apply(&mut self, setting: &Setting) -> Result<()>;
    /// Cheap periodic poll (battery, active stage…). Default: nothing.
    fn poll(&mut self) -> Result<Option<Battery>> {
        Ok(None)
    }
    fn raw_access(&mut self) -> Option<&mut dyn RawAccess> {
        None
    }
    /// Still reachable? Wireless devices may go to sleep.
    fn is_alive(&mut self) -> bool {
        true
    }
    /// Close the hidraw node after a burst of commands. OpenMKey never keeps a device open
    /// while idle, so programs that use it continuously (OpenRGB / TuxRGB) are not disturbed.
    fn release(&mut self) {}
}

/// Typed helpers for mice. All have default implementations delegating to [`Device::apply`],
/// so drivers only need to implement `Device`.
pub trait MouseDevice: Device {
    fn set_dpi(&mut self, stage: usize, x: u32, y: u32) -> Result<()> {
        self.apply(&Setting::Dpi { stage, x, y })
    }
    fn set_active_stage(&mut self, stage: usize) -> Result<()> {
        self.apply(&Setting::ActiveStage(stage))
    }
    fn set_polling_rate(&mut self, hz: u32) -> Result<()> {
        self.apply(&Setting::PollingRate(hz))
    }
    fn set_lift_off(&mut self, tenths_mm: u32) -> Result<()> {
        self.apply(&Setting::LiftOff(tenths_mm))
    }
    fn set_debounce(&mut self, ms: u32) -> Result<()> {
        self.apply(&Setting::Debounce(ms))
    }
    fn remap(&mut self, index: u8, action: ButtonAction) -> Result<()> {
        self.apply(&Setting::Button { index, action })
    }
    fn battery(&mut self) -> Result<Option<Battery>> {
        self.poll()
    }
}

/// Typed helpers for keyboards.
pub trait KeyboardDevice: Device {
    fn set_keycode(&mut self, layer: u8, row: u8, col: u8, code: u16) -> Result<()> {
        self.apply(&Setting::Keycode {
            layer,
            row,
            col,
            code,
        })
    }
    fn set_macro(&mut self, slot: u8, value: Macro) -> Result<()> {
        self.apply(&Setting::Macro { slot, value })
    }
    fn set_actuation(&mut self, hundredths_mm: u32) -> Result<()> {
        self.apply(&Setting::Actuation(hundredths_mm))
    }
}

impl<T: Device + ?Sized> MouseDevice for T {}
impl<T: Device + ?Sized> KeyboardDevice for T {}

/// Factory that recognises devices on the system.
pub trait Driver: Send {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    /// Inspect the enumeration and open the devices this driver handles.
    /// `claimed` contains `(vid, pid)` pairs already taken by a higher-priority driver.
    fn probe(&mut self, ctx: &mut crate::manager::ProbeContext) -> Vec<Box<dyn Device>>;
}

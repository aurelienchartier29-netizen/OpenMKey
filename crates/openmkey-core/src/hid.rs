//! Thin layer over `hidapi` (pure-Rust hidraw backend) with traffic logging.

use anyhow::{anyhow, Context, Result};
use hidapi::{BusType, HidApi, HidDevice};
use std::collections::VecDeque;
use std::ffi::CString;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One HID top-level collection as enumerated by hidapi.
#[derive(Clone, Debug)]
pub struct HidInterface {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub interface: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub product: String,
    pub manufacturer: String,
    pub serial: String,
    pub bus: Bus,
    pub release: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Usb,
    Bluetooth,
    Other,
}

impl HidInterface {
    pub fn is_mouse(&self) -> bool {
        self.usage_page == 0x01 && self.usage == 0x02
    }
    pub fn is_keyboard(&self) -> bool {
        self.usage_page == 0x01 && self.usage == 0x06
    }
    pub fn is_vendor(&self) -> bool {
        self.usage_page >= 0xFF00
    }
}

pub fn enumerate(api: &mut HidApi) -> Vec<HidInterface> {
    if let Err(e) = api.refresh_devices() {
        log::warn!("hid refresh failed: {e}");
    }
    api.device_list()
        .map(|d| HidInterface {
            path: d.path().to_string_lossy().into_owned(),
            vid: d.vendor_id(),
            pid: d.product_id(),
            interface: d.interface_number(),
            usage_page: d.usage_page(),
            usage: d.usage(),
            product: d.product_string().unwrap_or("").trim().to_string(),
            manufacturer: d.manufacturer_string().unwrap_or("").trim().to_string(),
            serial: d.serial_number().unwrap_or("").to_string(),
            bus: match d.bus_type() {
                BusType::Usb => Bus::Usb,
                BusType::Bluetooth => Bus::Bluetooth,
                _ => Bus::Other,
            },
            release: d.release_number(),
        })
        .collect()
}

static TRAFFIC: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static TRAFFIC_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_traffic_logging(on: bool) {
    TRAFFIC_ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn take_traffic() -> Vec<String> {
    TRAFFIC
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default()
}

fn log_traffic(dir: &str, data: &[u8]) {
    if !TRAFFIC_ENABLED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Ok(mut q) = TRAFFIC.lock() {
        if q.len() > 2000 {
            q.pop_front();
        }
        q.push_back(format!("{dir} {}", crate::hex(data)));
    }
}

/// Byte-level access to one HID node. Implemented by hidraw (through hidapi) and by test mocks.
pub trait Transport: Send {
    fn write(&mut self, data: &[u8]) -> Result<usize>;
    fn send_feature(&mut self, data: &[u8]) -> Result<()>;
    fn get_feature(&mut self, buf: &mut [u8]) -> Result<usize>;
    fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> Result<usize>;
    fn report_descriptor(&mut self) -> Option<Vec<u8>> {
        None
    }
}

struct HidrawTransport(HidDevice);

impl Transport for HidrawTransport {
    fn write(&mut self, data: &[u8]) -> Result<usize> {
        Ok(self.0.write(data)?)
    }
    fn send_feature(&mut self, data: &[u8]) -> Result<()> {
        Ok(self.0.send_feature_report(data)?)
    }
    fn get_feature(&mut self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.0.get_feature_report(buf)?)
    }
    fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> Result<usize> {
        Ok(self.0.read_timeout(buf, ms)?)
    }
    fn report_descriptor(&mut self) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; 4096];
        let n = self.0.get_report_descriptor(&mut buf).ok()?;
        buf.truncate(n);
        Some(buf)
    }
}

type Opener = Box<dyn FnMut() -> Result<Box<dyn Transport>> + Send>;

/// Maximum number of reports sent to one device per rolling second.
pub const MAX_WRITES_PER_SECOND: usize = 60;

struct Inner {
    dev: Option<Box<dyn Transport>>,
    opener: Opener,
    sent: VecDeque<Instant>,
}

impl Inner {
    fn dev(&mut self) -> Result<&mut Box<dyn Transport>> {
        if self.dev.is_none() {
            self.dev = Some((self.opener)()?);
        }
        Ok(self.dev.as_mut().unwrap())
    }

    /// Never flood a device: wait when the rolling one-second budget is used up.
    fn throttle(&mut self) {
        let now = Instant::now();
        while self
            .sent
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(1))
        {
            self.sent.pop_front();
        }
        if self.sent.len() >= MAX_WRITES_PER_SECOND {
            let wait = Duration::from_secs(1).saturating_sub(now.duration_since(self.sent[0]));
            std::thread::sleep(wait);
            self.sent.pop_front();
        }
        self.sent.push_back(Instant::now());
    }
}

fn open_hidraw(path: &str) -> Result<Box<dyn Transport>> {
    static API: std::sync::OnceLock<Option<Mutex<HidApi>>> = std::sync::OnceLock::new();
    let api = API
        .get_or_init(|| HidApi::new().ok().map(Mutex::new))
        .as_ref()
        .ok_or_else(|| anyhow!("hidapi indisponible"))?;
    let c = CString::new(path)?;
    let dev = api
        .lock()
        .map_err(|_| anyhow!("hidapi lock poisoned"))?
        .open_path(&c)
        .with_context(|| {
            crate::tr!(
                "ouverture de {} impossible (permissions udev ?)",
                "cannot open {} (udev permissions?)",
                path
            )
        })?;
    Ok(Box::new(HidrawTransport(dev)))
}

/// A hidraw node opened on demand.
///
/// The file descriptor is only held while OpenMKey talks to the device: drivers call
/// [`HidHandle::release`] (through [`crate::device::Device::release`]) once a burst of commands
/// is over, so programs that keep the device open permanently (OpenRGB / TuxRGB) are never
/// disturbed. Every outgoing report goes through a rate limiter.
pub struct HidHandle {
    inner: Mutex<Inner>,
    pub iface: HidInterface,
}

impl HidHandle {
    pub fn open(_api: &HidApi, iface: &HidInterface) -> Result<Self> {
        let path = iface.path.clone();
        let h = Self::with_opener(iface.clone(), Box::new(move || open_hidraw(&path)));
        h.inner.lock().unwrap().dev()?;
        Ok(h)
    }

    /// Build a handle over any transport (used by tests with a simulated device).
    pub fn with_opener(iface: HidInterface, opener: Opener) -> Self {
        Self {
            inner: Mutex::new(Inner {
                dev: None,
                opener,
                sent: VecDeque::new(),
            }),
            iface,
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> Result<T>) -> Result<T> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| anyhow!("device lock poisoned"))?;
        f(&mut g)
    }

    /// Close the file descriptor; the next call reopens it.
    pub fn release(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.dev = None;
        }
    }

    pub fn is_open(&self) -> bool {
        self.inner.lock().map(|g| g.dev.is_some()).unwrap_or(false)
    }

    /// Output report (interrupt OUT or SET_REPORT Output). `data[0]` = report ID (0 if none).
    pub fn write(&self, data: &[u8]) -> Result<usize> {
        log_traffic("→OUT", data);
        self.with(|i| {
            i.throttle();
            i.dev()?.write(data)
        })
    }

    pub fn send_feature(&self, data: &[u8]) -> Result<()> {
        log_traffic("→FEAT", data);
        self.with(|i| {
            i.throttle();
            i.dev()?.send_feature(data)
        })
    }

    /// `buf[0]` must contain the report ID. Returns bytes read (including report ID).
    pub fn get_feature(&self, buf: &mut [u8]) -> Result<usize> {
        let n = self.with(|i| i.dev()?.get_feature(buf))?;
        log_traffic("←FEAT", &buf[..n]);
        Ok(n)
    }

    pub fn read_timeout(&self, buf: &mut [u8], ms: i32) -> Result<usize> {
        let n = self.with(|i| i.dev()?.read_timeout(buf, ms))?;
        if n > 0 {
            log_traffic("←IN", &buf[..n]);
        }
        Ok(n)
    }

    /// Read input reports until `pred` accepts one or the timeout expires.
    pub fn read_until(
        &self,
        len: usize,
        timeout: Duration,
        mut pred: impl FnMut(&[u8]) -> bool,
    ) -> Result<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let mut buf = vec![0u8; len.max(1)];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(anyhow!(crate::tr!(
                    "délai dépassé en attente de réponse",
                    "timed out waiting for an answer"
                )));
            }
            let n = self.read_timeout(&mut buf, left.as_millis().max(1) as i32)?;
            if n > 0 && pred(&buf[..n]) {
                return Ok(buf[..n].to_vec());
            }
        }
    }

    /// Discard pending input reports.
    pub fn drain(&self) {
        let _ = self.with(|i| {
            let d = i.dev()?;
            let mut buf = [0u8; 128];
            while let Ok(n) = d.read_timeout(&mut buf, 0) {
                if n == 0 {
                    break;
                }
            }
            Ok(())
        });
    }

    pub fn report_descriptor(&self) -> Option<Vec<u8>> {
        self.with(|i| Ok(i.dev()?.report_descriptor()))
            .ok()
            .flatten()
    }
}

impl crate::device::RawAccess for HidHandle {
    fn raw(
        &mut self,
        kind: crate::device::RawKind,
        data: &[u8],
        read_len: usize,
    ) -> Result<Vec<u8>> {
        use crate::device::RawKind::*;
        match kind {
            Output => {
                self.write(data)?;
                if read_len > 0 {
                    let mut b = vec![0u8; read_len];
                    let n = self.read_timeout(&mut b, 250)?;
                    b.truncate(n);
                    return Ok(b);
                }
                Ok(vec![])
            }
            Feature => {
                self.send_feature(data)?;
                Ok(vec![])
            }
            GetFeature => {
                let mut b = vec![0u8; read_len.max(data.len()).max(2)];
                b[0] = *data.first().unwrap_or(&0);
                let n = self.get_feature(&mut b)?;
                b.truncate(n);
                Ok(b)
            }
            Read => {
                let mut b = vec![0u8; read_len.max(64)];
                let n = self.read_timeout(&mut b, 500)?;
                b.truncate(n);
                Ok(b)
            }
        }
    }
}

/// Parse a list of report IDs whose Input/Output/Feature items exist, from a raw report descriptor.
/// Returns (report_id, kind, size_in_bytes) triples. Minimal parser, enough for protocol fingerprinting.
pub fn descriptor_reports(desc: &[u8]) -> Vec<(u8, &'static str, usize)> {
    let mut out: Vec<(u8, &'static str, usize)> = Vec::new();
    let (mut i, mut report_id, mut size, mut count) = (0usize, 0u8, 0u32, 0u32);
    let mut acc: std::collections::HashMap<(u8, &'static str), u32> = Default::default();
    while i < desc.len() {
        let b = desc[i];
        if b == 0xFE {
            // long item
            let len = *desc.get(i + 1).unwrap_or(&0) as usize;
            i += 3 + len;
            continue;
        }
        let sz = match b & 0x03 {
            3 => 4,
            n => n as usize,
        };
        let mut val: u32 = 0;
        for k in 0..sz {
            val |= (*desc.get(i + 1 + k).unwrap_or(&0) as u32) << (8 * k);
        }
        let tag = b & 0xFC;
        match tag {
            0x84 => report_id = val as u8,
            0x74 => size = val,
            0x94 => count = val,
            0x80 | 0x90 | 0xB0 => {
                let kind = match tag {
                    0x80 => "input",
                    0x90 => "output",
                    _ => "feature",
                };
                *acc.entry((report_id, kind)).or_default() += size * count;
            }
            _ => {}
        }
        i += 1 + sz;
    }
    for ((id, kind), bits) in acc {
        out.push((id, kind, (bits as usize).div_ceil(8)));
    }
    out.sort();
    out
}

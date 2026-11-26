//! Device I/O thread: owns the DeviceManager, never blocks the UI.
//!
//! Rules followed for every write (see SECURITE.md):
//! * the setting is checked against the limits the device announced ([`Setting::validate`]);
//! * nothing is written when the device already has the value;
//! * the device is read back afterwards and the result compared;
//! * the previous value is kept so the change can be undone;
//! * hidraw nodes are closed as soon as the queue is empty;
//! * nothing runs periodically while idle: hot-plug comes from netlink, batteries are read
//!   every few minutes, the focused application is only watched when per-app rules exist.

use openmkey_core::device::RawKind;
use openmkey_core::macros::{Macro, VirtualInput};
use openmkey_core::profiles::{select_profile, Config};
use openmkey_core::udev::UdevOptions;
use openmkey_core::*;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Cmd {
    Refresh,
    Select(String),
    Reload,
    Apply(Setting),
    Undo,
    /// Write back the values the selected device had when OpenMKey first read it.
    RestoreSession,
    RawSend {
        data: Vec<u8>,
        kind: RawKind,
        len: usize,
    },
    Sniff(bool),
    SetOptions(ProbeOptions),
    InstallUdev(UdevOptions),
    MacroPlay(Macro),
    ApplyProfile {
        name: String,
        settings: Vec<Setting>,
    },
    LoadDefinition(String),
    /// A hidraw node appeared or disappeared (from the netlink thread).
    Hotplug,
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub info: DeviceInfo,
    pub battery: Option<Battery>,
    pub empty: bool,
}

pub enum Event {
    Devices(Vec<Summary>),
    Selected(Option<Box<(DeviceInfo, Capabilities, DeviceState)>>),
    State(DeviceState),
    Battery(String, Option<Battery>),
    Toast(String, bool),
    /// A change was written and confirmed; `undo` tells whether "Undo" can be offered.
    Applied {
        desc: String,
        undo: bool,
    },
    Busy(bool),
    Log(Vec<(String, i32)>),
    Loaded {
        udev_denied: usize,
        ratbag: bool,
        openrazer: bool,
    },
    Focus {
        app: String,
        profile: String,
    },
    MacroDone,
    UdevInstalled(bool),
    /// Programs that configure the same settings (never lighting tools).
    Conflicts(Vec<String>),
}

/// True while the I/O thread talks to a device: a relaunch waits for it (never cut a write).
pub static IO_BUSY: AtomicBool = AtomicBool::new(false);

const BATTERY_EVERY: Duration = Duration::from_secs(300);
const APPWATCH_EVERY: Duration = Duration::from_secs(2);
const FALLBACK_REFRESH_EVERY: Duration = Duration::from_secs(5);
/// Let every interface of a freshly plugged device appear before probing.
const HOTPLUG_SETTLE: Duration = Duration::from_millis(400);

pub struct Worker {
    mgr: DeviceManager,
    tx: Sender<Event>,
    notify: fn(),
    config: Arc<Mutex<Config>>,
    selected: Option<String>,
    /// Last state read from each device (validation, undo, "skip if unchanged").
    states: HashMap<String, DeviceState>,
    /// State when OpenMKey first read the device during this session.
    session: HashMap<String, DeviceState>,
    undo: HashMap<String, Vec<Setting>>,
    batteries: HashMap<String, Option<Battery>>,
    sniff: bool,
    applied: HashMap<String, String>,
    last_focus: String,
    hotplug: bool,
    pending: VecDeque<Cmd>,
}

impl Worker {
    pub fn spawn(
        rx: Receiver<Cmd>,
        tx: Sender<Event>,
        self_tx: Sender<Cmd>,
        notify: fn(),
        config: Arc<Mutex<Config>>,
        opts: ProbeOptions,
    ) {
        std::thread::Builder::new()
            .name("openmkey-io".into())
            .spawn(move || {
                let hotplug = openmkey_core::hotplug::spawn(move |ev| {
                    log::debug!("uevent {:?} {:?}", ev.action, ev.devname);
                    let _ = self_tx.send(Cmd::Hotplug);
                })
                .map_err(|e| log::warn!("hot-plug monitor unavailable ({e}), polling every 5 s"))
                .is_ok();
                let mut w = Worker {
                    mgr: DeviceManager::new(opts),
                    tx,
                    notify,
                    config,
                    selected: None,
                    states: HashMap::new(),
                    session: HashMap::new(),
                    undo: HashMap::new(),
                    batteries: HashMap::new(),
                    sniff: false,
                    applied: HashMap::new(),
                    last_focus: String::new(),
                    hotplug,
                    pending: VecDeque::new(),
                };
                w.run(rx);
            })
            .expect("worker thread");
    }

    fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        (self.notify)();
    }

    fn toast(&self, msg: impl Into<String>, err: bool) {
        self.send(Event::Toast(msg.into(), err));
    }

    fn loaded(&self) {
        self.send(Event::Loaded {
            udev_denied: udev::inaccessible_hidraw(),
            ratbag: openmkey_core::drivers::ratbag::RatbagDriver::available(),
            openrazer: openmkey_core::drivers::openrazer::available(),
        });
    }

    fn watching_apps(&self) -> bool {
        self.config
            .lock()
            .map(|c| {
                c.auto_switch
                    && c.devices
                        .values()
                        .any(|d| d.profiles.iter().any(|p| !p.apps.is_empty()))
            })
            .unwrap_or(false)
    }

    fn run(&mut self, rx: Receiver<Cmd>) {
        self.refresh(true);
        self.loaded();
        self.check_conflicts();
        self.auto_profiles(
            &self
                .mgr
                .devices
                .iter()
                .map(|d| d.info().id.clone())
                .collect::<Vec<_>>(),
        );
        let now = Instant::now();
        let (mut next_battery, mut next_watch, mut next_refresh) =
            (now + BATTERY_EVERY, now, now + FALLBACK_REFRESH_EVERY);
        loop {
            // Next thing that has to happen on its own; None = sleep until a command arrives.
            let mut deadline: Option<Instant> = None;
            let mut consider =
                |t: Instant| deadline = Some(deadline.map_or(t, |d: Instant| d.min(t)));
            if self.batteries.values().any(|b| b.is_some()) {
                consider(next_battery);
            }
            let watch = self.watching_apps();
            if watch {
                consider(next_watch);
            }
            if !self.hotplug {
                consider(next_refresh);
            }
            if self.sniff {
                consider(Instant::now() + Duration::from_millis(200));
            }
            let cmd = if let Some(c) = self.pending.pop_front() {
                Some(c)
            } else {
                match deadline {
                    None => match rx.recv() {
                        Ok(c) => Some(c),
                        Err(_) => break,
                    },
                    Some(d) => match rx.recv_timeout(d.saturating_duration_since(Instant::now())) {
                        Ok(c) => Some(c),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    },
                }
            };
            if let Some(cmd) = cmd {
                IO_BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
                self.handle(cmd, &rx);
            }
            let now = Instant::now();
            if !self.hotplug && now >= next_refresh {
                self.refresh(false);
                next_refresh = now + FALLBACK_REFRESH_EVERY;
            }
            if now >= next_battery {
                self.poll_batteries();
                next_battery = now + BATTERY_EVERY;
            }
            if watch && now >= next_watch {
                self.watch_apps();
                next_watch = now + APPWATCH_EVERY;
            }
            if self.sniff {
                let t = openmkey_core::hid::take_traffic();
                if !t.is_empty() {
                    self.send(Event::Log(
                        t.into_iter()
                            .map(|l| (l.clone(), if l.starts_with('←') { 1 } else { 0 }))
                            .collect(),
                    ));
                }
            }
            // Never keep a hidraw node open while idle.
            if self.pending.is_empty() {
                self.mgr.release_all();
                IO_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    fn summaries(&self) -> Vec<Summary> {
        self.mgr
            .devices
            .iter()
            .map(|d| Summary {
                info: d.info().clone(),
                battery: self.batteries.get(&d.info().id).cloned().flatten(),
                empty: d.capabilities().is_empty(),
            })
            .collect()
    }

    /// Re-enumerate. Returns the ids of devices that appeared.
    fn refresh(&mut self, force: bool) -> Vec<String> {
        let before: Vec<String> = self
            .mgr
            .devices
            .iter()
            .map(|d| d.info().id.clone())
            .collect();
        let changed = self.mgr.refresh();
        let ids: Vec<String> = self
            .mgr
            .devices
            .iter()
            .map(|d| d.info().id.clone())
            .collect();
        let added: Vec<String> = ids
            .iter()
            .filter(|i| !before.contains(i))
            .cloned()
            .collect();
        if changed || force {
            for id in &ids {
                if !self.batteries.contains_key(id) {
                    if let Some(d) = self.mgr.get_mut(id) {
                        let b = if d.capabilities().battery {
                            d.poll().ok().flatten()
                        } else {
                            None
                        };
                        self.batteries.insert(id.clone(), b);
                    }
                }
            }
            self.batteries.retain(|k, _| ids.contains(k));
            self.states.retain(|k, _| ids.contains(k));
            self.applied.retain(|k, _| ids.contains(k));
            self.send(Event::Devices(self.summaries()));
            if let Some(sel) = self.selected.clone() {
                if !ids.contains(&sel) {
                    self.selected = None;
                    self.send(Event::Selected(None));
                    self.toast(tr!("Périphérique déconnecté", "Device disconnected"), false);
                }
            }
            if self.selected.is_none() {
                if let Some(first) = ids.first().cloned() {
                    self.select(first);
                }
            }
        }
        added
    }

    fn read(&mut self, id: &str) -> Result<DeviceState, String> {
        let d = self
            .mgr
            .get_mut(id)
            .ok_or_else(|| tr!("périphérique absent", "device missing").to_string())?;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.read_state())) {
            Ok(Ok(s)) => {
                self.states.insert(id.to_string(), s.clone());
                self.session
                    .entry(id.to_string())
                    .or_insert_with(|| s.clone());
                Ok(s)
            }
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err(tr!(
                "le pilote a planté pendant la lecture",
                "the driver crashed while reading"
            )
            .into()),
        }
    }

    fn select(&mut self, id: String) {
        self.send(Event::Busy(true));
        let Some(d) = self.mgr.get_mut(&id) else {
            self.send(Event::Busy(false));
            return;
        };
        let (info, caps) = (d.info().clone(), d.capabilities().clone());
        let res = self.read(&id);
        self.selected = Some(id.clone());
        match res {
            Ok(state) => {
                self.batteries.insert(id, state.battery);
                self.send(Event::Selected(Some(Box::new((info, caps, state)))));
            }
            Err(e) => {
                self.send(Event::Selected(Some(Box::new((
                    info,
                    caps,
                    DeviceState::default(),
                )))));
                self.toast(
                    tr!("Lecture impossible : {}", "Cannot read the device: {}", e),
                    true,
                );
            }
        }
        self.send(Event::Busy(false));
    }

    fn reread(&mut self) {
        if let Some(id) = self.selected.clone() {
            match self.read(&id) {
                Ok(s) => self.send(Event::State(s)),
                Err(e) => self.toast(tr!("Relecture : {}", "Read-back: {}", e), true),
            }
        }
    }

    /// Merge queued slider moves: only the last value of each field is written.
    fn coalesce(&mut self, first: Setting, rx: &Receiver<Cmd>) -> Setting {
        let key = first.key();
        let mut latest = first;
        loop {
            match rx.try_recv() {
                Ok(Cmd::Apply(s)) if s.key() == key => latest = s,
                Ok(other) => self.pending.push_back(other),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        latest
    }

    /// Validate, write, read back. Returns the undo entry when the change was confirmed.
    fn write(&mut self, id: &str, s: &Setting, quiet: bool) -> Result<Option<Setting>, String> {
        let Some(d) = self.mgr.get_mut(id) else {
            return Err(tr!("périphérique absent", "device missing").into());
        };
        let caps = d.capabilities().clone();
        let before = match self.states.get(id) {
            Some(s) => s.clone(),
            None => self.read(id)?,
        };
        let s = s.validate(&caps, &before)?;
        if !s.is_action() && before.current_for(&s).as_ref() == Some(&s) {
            return Ok(None); // already set: nothing is sent to the device
        }
        let undo = before.current_for(&s);
        let d = self.mgr.get_mut(id).unwrap();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.apply(&s)))
            .unwrap_or_else(|_| {
                Err(anyhow::anyhow!(tr!(
                    "le pilote a planté",
                    "the driver crashed"
                )))
            })
            .map_err(|e| e.to_string())?;
        let after = self.read(id)?;
        match after.confirms(&s) {
            Some(false) => {
                if !quiet {
                    self.toast(
                        tr!(
                            "{} : l'appareil n'a pas confirmé la nouvelle valeur",
                            "{}: the device did not confirm the new value",
                            s.describe()
                        ),
                        true,
                    );
                }
                Ok(None)
            }
            _ => Ok(undo),
        }
    }

    fn apply_one(&mut self, s: Setting, record_undo: bool) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        let slow = matches!(
            s,
            Setting::FactoryReset
                | Setting::DonglePair
                | Setting::SurfaceCalibration
                | Setting::Macro { .. }
        );
        if slow {
            self.send(Event::Busy(true));
        }
        let desc = s.describe();
        match self.write(&id, &s, false) {
            Ok(undo) => {
                let can_undo = record_undo && undo.is_some();
                if let (true, Some(u)) = (record_undo, undo) {
                    let stack = self.undo.entry(id.clone()).or_default();
                    stack.push(u);
                    if stack.len() > 50 {
                        stack.remove(0);
                    }
                }
                if let Some(st) = self.states.get(&id).cloned() {
                    self.send(Event::State(st));
                }
                self.send(Event::Applied {
                    desc: if slow {
                        tr!("{} : terminé", "{}: done", desc)
                    } else {
                        desc
                    },
                    undo: can_undo,
                });
            }
            Err(e) => {
                self.toast(tr!("{} — refusé : {}", "{} — refused: {}", desc, e), true);
                self.reread();
            }
        }
        if slow {
            self.send(Event::Busy(false));
        }
    }

    fn handle(&mut self, cmd: Cmd, rx: &Receiver<Cmd>) {
        match cmd {
            Cmd::Refresh => {
                self.send(Event::Busy(true));
                let added = self.refresh(true);
                self.loaded();
                self.check_conflicts();
                self.auto_profiles(&added);
                self.send(Event::Busy(false));
            }
            Cmd::Hotplug => {
                // Coalesce the burst of uevents one device produces.
                std::thread::sleep(HOTPLUG_SETTLE);
                while let Ok(c) = rx.try_recv() {
                    if !matches!(c, Cmd::Hotplug) {
                        self.pending.push_back(c);
                    }
                }
                let added = self.refresh(false);
                if !added.is_empty() {
                    self.check_conflicts();
                    self.auto_profiles(&added);
                }
            }
            Cmd::Select(id) => self.select(id),
            Cmd::Reload => {
                if let Some(id) = self.selected.clone() {
                    self.select(id);
                }
            }
            Cmd::Apply(s) => {
                let s = self.coalesce(s, rx);
                self.apply_one(s, true);
            }
            Cmd::Undo => {
                let Some(id) = self.selected.clone() else {
                    return;
                };
                match self.undo.get_mut(&id).and_then(|v| v.pop()) {
                    Some(prev) => {
                        let desc = prev.describe();
                        match self.write(&id, &prev, false) {
                            Ok(_) => {
                                if let Some(st) = self.states.get(&id).cloned() {
                                    self.send(Event::State(st));
                                }
                                self.toast(tr!("Annulé : {}", "Undone: {}", desc), false);
                            }
                            Err(e) => self.toast(
                                tr!("Annulation impossible : {}", "Cannot undo: {}", e),
                                true,
                            ),
                        }
                    }
                    None => self.toast(tr!("Rien à annuler", "Nothing to undo"), false),
                }
            }
            Cmd::RestoreSession => {
                let Some(id) = self.selected.clone() else {
                    return;
                };
                let (Some(start), Some(d)) =
                    (self.session.get(&id).cloned(), self.mgr.get_mut(&id))
                else {
                    return;
                };
                let caps = d.capabilities().clone();
                let target = start.to_settings(&caps);
                self.send(Event::Busy(true));
                let n = self.write_settings(&id, &target);
                self.undo.remove(&id);
                if let Some(st) = self.states.get(&id).cloned() {
                    self.send(Event::State(st));
                }
                self.toast(
                    if n == 0 {
                        tr!(
                            "Rien à restaurer : l'appareil a déjà ses valeurs d'origine",
                            "Nothing to restore: the device already has its original values"
                        )
                        .to_string()
                    } else {
                        tr!(
                            "{} réglage(s) remis comme à l'ouverture",
                            "{} setting(s) restored to their original values",
                            n
                        )
                    },
                    false,
                );
                self.send(Event::Busy(false));
            }
            Cmd::RawSend { data, kind, len } => {
                let dev_mode = self
                    .config
                    .lock()
                    .map(|c| c.developer_mode)
                    .unwrap_or(false);
                if !dev_mode {
                    self.toast(
                        tr!(
                            "Console HID réservée au mode développeur",
                            "The HID console requires developer mode"
                        ),
                        true,
                    );
                    return;
                }
                let Some(id) = self.selected.clone() else {
                    return;
                };
                let Some(d) = self.mgr.get_mut(&id) else {
                    return;
                };
                let mut lines = vec![(format!("→ {:?} {}", kind, hex(&data)), 0)];
                match d.raw_access() {
                    Some(raw) => match raw.raw(kind, &data, len) {
                        Ok(r) if !r.is_empty() => lines.push((format!("← {}", hex(&r)), 1)),
                        Ok(_) => lines.push((
                            tr!("✓ envoyé (pas de réponse lue)", "✓ sent (no answer read)").into(),
                            2,
                        )),
                        Err(e) => lines.push((format!("✗ {e}"), 3)),
                    },
                    None => lines.push((
                        tr!(
                            "✗ accès brut indisponible pour ce périphérique",
                            "✗ no raw access for this device"
                        )
                        .into(),
                        3,
                    )),
                }
                self.send(Event::Log(lines));
            }
            Cmd::Sniff(on) => {
                self.sniff = on;
                openmkey_core::hid::set_traffic_logging(on);
            }
            Cmd::SetOptions(o) => {
                self.mgr.set_options(o);
                let added = self.refresh(true);
                self.auto_profiles(&added);
            }
            Cmd::InstallUdev(o) => {
                self.send(Event::Busy(true));
                match udev::install(o) {
                    Ok(()) => {
                        std::thread::sleep(Duration::from_millis(800));
                        self.toast(
                            tr!(
                                "Règles udev installées — rebranchez vos périphériques si besoin",
                                "udev rules installed — replug your devices if needed"
                            ),
                            false,
                        );
                        self.send(Event::UdevInstalled(true));
                        self.mgr.devices.clear();
                        self.refresh(true);
                    }
                    Err(e) => {
                        self.toast(
                            tr!(
                                "Installation des règles : {}",
                                "Installing the rules: {}",
                                e
                            ),
                            true,
                        );
                        self.send(Event::UdevInstalled(false));
                    }
                }
                self.loaded();
                self.send(Event::Busy(false));
            }
            Cmd::MacroPlay(m) => {
                let tx = self.tx.clone();
                let notify = self.notify;
                std::thread::spawn(move || {
                    let r = VirtualInput::new().and_then(|v| {
                        std::thread::sleep(Duration::from_millis(400));
                        v.play(&m, &Arc::new(AtomicBool::new(false)))
                    });
                    if let Err(e) = r {
                        let _ = tx.send(Event::Toast(e.to_string(), true));
                    }
                    let _ = tx.send(Event::MacroDone);
                    notify();
                });
            }
            Cmd::ApplyProfile { name, settings } => {
                if let Some(id) = self.selected.clone() {
                    self.apply_profile(&name, &settings, &id, true);
                }
            }
            Cmd::LoadDefinition(path) => {
                let Some(id) = self.selected.clone() else {
                    return;
                };
                let Some(d) = self.mgr.get_mut(&id) else {
                    return;
                };
                let (vid, pid) = (d.info().vid, d.info().pid);
                match openmkey_core::drivers::via::ViaDevice::install_definition(
                    vid,
                    pid,
                    path.trim(),
                ) {
                    Ok(()) => {
                        self.toast(
                            tr!(
                                "Définition enregistrée — rechargement du clavier",
                                "Definition saved — reloading the keyboard"
                            ),
                            false,
                        );
                        self.mgr.devices.retain(|d| d.info().id != id);
                        self.selected = None;
                        self.refresh(true);
                        self.select(id);
                    }
                    Err(e) => self.toast(
                        tr!("Définition invalide : {}", "Invalid definition: {}", e),
                        true,
                    ),
                }
            }
        }
    }

    /// Write only the settings that differ from the device's current state.
    /// Returns how many were written.
    fn write_settings(&mut self, id: &str, settings: &[Setting]) -> usize {
        let current = match self.states.get(id) {
            Some(s) => s.clone(),
            None => match self.read(id) {
                Ok(s) => s,
                Err(_) => return 0,
            },
        };
        // Stage count first so stage indices exist, active stage last.
        let mut todo = current.diff(settings);
        todo.sort_by_key(|s| match s {
            Setting::StageCount(_) => 0,
            Setting::ActiveStage(_) => 2,
            _ => 1,
        });
        let mut n = 0;
        for s in &todo {
            match self.write(id, s, true) {
                Ok(_) => n += 1,
                Err(e) => log::warn!("{}: {e}", s.describe()),
            }
        }
        n
    }

    fn apply_profile(&mut self, name: &str, settings: &[Setting], id: &str, announce: bool) {
        self.send(Event::Busy(true));
        let n = self.write_settings(id, settings);
        let dev = self
            .mgr
            .get_mut(id)
            .map(|d| d.info().name.clone())
            .unwrap_or_default();
        if announce || n > 0 {
            self.toast(
                tr!(
                    "Profil « {} » appliqué à {} ({} changement(s))",
                    "Profile “{}” applied to {} ({} change(s))",
                    name,
                    dev,
                    n
                ),
                false,
            );
        }
        if Some(id) == self.selected.as_deref() {
            if let Some(st) = self.states.get(id).cloned() {
                self.send(Event::State(st));
            }
        }
        self.send(Event::Busy(false));
    }

    /// Give freshly plugged devices their profile (DPI, polling rate, buttons, sensor LED).
    fn auto_profiles(&mut self, ids: &[String]) {
        let cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        if !cfg.auto_switch {
            return;
        }
        let focused = if self.watching_apps() {
            openmkey_core::appwatch::focused_app()
        } else {
            None
        };
        let running = if self.watching_apps() {
            openmkey_core::appwatch::running_processes()
        } else {
            Default::default()
        };
        for id in ids {
            let Some(vp) = self.mgr.get_mut(id).map(|d| d.info().vidpid()) else {
                continue;
            };
            let Some(dp) = cfg.devices.get(&vp) else {
                continue;
            };
            if let Some(p) = select_profile(dp, focused.as_deref(), &running) {
                self.applied.insert(id.clone(), p.name.clone());
                let (n, s) = (p.name.clone(), p.settings.clone());
                self.apply_profile(&n, &s, id, false);
            }
        }
    }

    fn check_conflicts(&mut self) {
        let mut bridges = Vec::new();
        for d in &self.mgr.devices {
            let i = d.info();
            if i.support == SupportLevel::Bridge || i.support == SupportLevel::Demo {
                continue;
            }
            if i.vid == 0x1532 {
                bridges.push("openrazer-daemon");
            }
            if i.vid == 0x046D {
                bridges.push("ratbagd");
            }
        }
        let found: Vec<String> = openmkey_core::conflicts::detect(&bridges)
            .into_iter()
            .map(|c| c.name.to_string())
            .collect();
        self.send(Event::Conflicts(found));
    }

    fn poll_batteries(&mut self) {
        let ids: Vec<String> = self
            .batteries
            .iter()
            .filter(|(_, b)| b.is_some())
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            if let Some(d) = self.mgr.get_mut(&id) {
                if let Ok(b) = d.poll() {
                    if self.batteries.get(&id).cloned().flatten() != b {
                        self.batteries.insert(id.clone(), b);
                        self.send(Event::Battery(id, b));
                    }
                }
            }
        }
    }

    fn watch_apps(&mut self) {
        let cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        let focused = openmkey_core::appwatch::focused_app();
        let running = openmkey_core::appwatch::running_processes();
        let focus_str = focused.clone().unwrap_or_default();
        let mut active_name = String::new();
        let targets: Vec<(String, String)> = self
            .mgr
            .devices
            .iter()
            .map(|d| (d.info().id.clone(), d.info().vidpid()))
            .collect();
        for (id, vp) in targets {
            let Some(dp) = cfg.devices.get(&vp) else {
                continue;
            };
            if let Some(p) = select_profile(dp, focused.as_deref(), &running) {
                if Some(&id) == self.selected.as_ref() {
                    active_name = p.name.clone();
                }
                if self.applied.get(&id) != Some(&p.name) {
                    self.applied.insert(id.clone(), p.name.clone());
                    let (n, s) = (p.name.clone(), p.settings.clone());
                    self.apply_profile(&n, &s, &id, false);
                }
            }
        }
        if focus_str != self.last_focus || !active_name.is_empty() {
            self.last_focus = focus_str.clone();
            self.send(Event::Focus {
                app: focus_str,
                profile: active_name,
            });
        }
    }
}

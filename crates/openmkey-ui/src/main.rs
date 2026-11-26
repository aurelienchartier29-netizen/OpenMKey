//! OpenMKey — configure gaming mice and keyboards on Linux.

slint::include_modules!();

mod desktop_theme;
mod system;
mod theme;
mod tray;
mod ui;
mod update;
mod worker;

use openmkey_core::i18n::{self, Lang};
use openmkey_core::profiles::Config;
use openmkey_core::tr;
use openmkey_core::udev::{self, UdevOptions};
use openmkey_core::{DeviceManager, ProbeOptions, VERSION};
use slint::ComponentHandle;
use std::sync::{mpsc, Arc, Mutex};

fn help() -> &'static str {
    tr!(
        "OpenMKey — configuration de souris et claviers sous Linux

Usage : openmkey [OPTIONS]

  --demo                 Ajoute des périphériques simulés (souris 8K, clavier Hall Effect)
  --list                 Liste les périphériques détectés et leurs capacités (sans interface)
  --print-udev-rules     Affiche les règles udev (ajoutez --uinput pour les macros logicielles)
  --install-udev         Installe les règles udev via pkexec puis quitte
  --software             Force le rendu logiciel (ni Vulkan ni OpenGL)
  --setup                Relance l'assistant de configuration
  --background           Démarre dans la zone de notification (si « rester actif » est activé)
  --tray                 Idem, quel que soit le réglage « démarrer réduit »
  --check-update         Vérifie la présence d'une nouvelle version sur GitHub puis quitte
  --version              Affiche la version
  -h, --help             Affiche cette aide

Variables : OPENMKEY_RENDERER=vulkan|opengl|software, OPENMKEY_LANG=fr|en, RUST_LOG=debug",
        "OpenMKey — mouse and keyboard configuration for Linux

Usage: openmkey [OPTIONS]

  --demo                 Add simulated devices (8K mouse, Hall Effect keyboard)
  --list                 List detected devices and their capabilities (no window)
  --print-udev-rules     Print the udev rules (add --uinput for software macros)
  --install-udev         Install the udev rules through pkexec, then exit
  --software             Force software rendering (neither Vulkan nor OpenGL)
  --setup                Run the setup wizard again
  --background           Start in the system tray (when “keep running” is on)
  --tray                 Same, whatever the “start minimised” setting
  --check-update         Check GitHub for a new version, then exit
  --version              Print the version
  -h, --help             Print this help

Environment: OPENMKEY_RENDERER=vulkan|opengl|software, OPENMKEY_LANG=fr|en, RUST_LOG=debug"
    )
}

/// Language from the configuration ("auto" = system locale), for core strings and the UI.
pub fn apply_language(code: &str) {
    let lang = std::env::var("OPENMKEY_LANG")
        .ok()
        .and_then(|l| Lang::parse(&l))
        .or_else(|| Lang::parse(code))
        .unwrap_or_else(i18n::detect);
    i18n::set(lang);
    // French is the source language of the .slint files: "" selects it.
    if let Err(e) = slint::select_bundled_translation(if lang == Lang::En { "en" } else { "" }) {
        log::debug!("bundled translation: {e:?}");
    }
}

/// Give freed heap memory back to the system (after hiding or minimising the window).
pub fn release_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: malloc_trim only walks glibc's own arenas.
    unsafe {
        libc::malloc_trim(0);
    }
}

fn vulkan_loader_present() -> bool {
    // SAFETY: dlopen/dlclose of the system Vulkan loader, nothing is called through it here.
    unsafe {
        let h = libc::dlopen(
            c"libvulkan.so.1".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_LOCAL,
        );
        if h.is_null() {
            return false;
        }
        libc::dlclose(h);
        true
    }
}

/// Renderer choice. Vulkan (FemtoVG on wgpu, Vulkan backend only) when the system has a
/// Vulkan driver, so OpenGL is never initialised for nothing; otherwise OpenGL, then the
/// software renderer. Returns the renderer name for the log.
fn select_backend(software: bool, custom_bar: bool) -> &'static str {
    use slint::wgpu_30::{wgpu, WGPUConfiguration, WGPUSettings};
    let wanted = std::env::var("OPENMKEY_RENDERER")
        .unwrap_or_default()
        .to_lowercase();
    let hook = |b: slint::BackendSelector| {
        b.with_winit_window_attributes_hook(move |attrs| {
            use slint::winit_030::winit::platform::startup_notify::WindowAttributesExtStartupNotify;
            use slint::winit_030::winit::platform::{
                wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11,
            };
            use slint::winit_030::winit::window::ActivationToken;
            let mut attrs = attrs.with_decorations(!custom_bar);
            // Same identifier everywhere: Wayland app_id, X11 WM_CLASS (instance and class),
            // desktop file name and StartupWMClass.
            attrs = WindowAttributesExtX11::with_name(attrs, system::APP_ID, system::APP_ID);
            attrs = WindowAttributesExtWayland::with_name(attrs, system::APP_ID, system::APP_ID);
            let token = system::ACTIVATION_TOKEN
                .lock()
                .ok()
                .and_then(|mut t| t.take())
                .filter(|t| !t.is_empty())
                .or_else(|| std::env::var("XDG_ACTIVATION_TOKEN").ok());
            if let Some(t) = token {
                attrs = attrs.with_activation_token(ActivationToken::from_raw(t));
            }
            attrs
        })
    };
    if std::env::var_os("SLINT_BACKEND").is_some() {
        let _ = hook(slint::BackendSelector::new()).select();
        return "SLINT_BACKEND";
    }
    if !software
        && wanted != "software"
        && wanted != "opengl"
        && wanted != "femtovg"
        && vulkan_loader_present()
    {
        let mut settings = WGPUSettings::default();
        settings.backends = wgpu::Backends::VULKAN;
        let sel = hook(
            slint::BackendSelector::new()
                .backend_name("winit".into())
                .renderer_name("femtovg-wgpu".into()),
        )
        .require_wgpu_30(WGPUConfiguration::Automatic(settings));
        if sel.select().is_ok() {
            return "vulkan";
        }
        log::info!("no Vulkan adapter: falling back to OpenGL");
    }
    if !software && wanted != "software" {
        let sel = hook(
            slint::BackendSelector::new()
                .backend_name("winit".into())
                .renderer_name("femtovg".into()),
        );
        if sel.select().is_ok() {
            return "opengl";
        }
    }
    let _ = hook(
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into()),
    )
    .select();
    "software"
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Privileged helper started through pkexec: nothing else runs as root.
    if args.first().map(String::as_str) == Some("--udev-helper") {
        std::process::exit(udev::helper_main(&args[1..]));
    }
    let config = Config::load();
    apply_language(&config.language);
    let has = |f: &str| args.iter().any(|a| a == f);
    if has("-h") || has("--help") {
        println!("{}", help());
        return;
    }
    if has("--version") || has("-V") {
        println!("OpenMKey {VERSION}");
        return;
    }
    let uopts = UdevOptions {
        uinput: has("--uinput"),
    };
    if has("--print-udev-rules") {
        print!("{}", udev::generate(uopts));
        return;
    }
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!(
            "{}",
            tr!(
                "OpenMKey ne s'exécute jamais en root. Lancez-le avec votre compte : l'accès aux périphériques passe par les règles udev (uaccess).",
                "OpenMKey never runs as root. Start it from your own account: device access goes through the udev rules (uaccess)."
            )
        );
        std::process::exit(1);
    }
    if has("--install-udev") {
        match udev::install(uopts) {
            Ok(()) => println!(
                "{}",
                tr!(
                    "Règles installées dans {}",
                    "Rules installed in {}",
                    udev::RULES_PATH
                )
            ),
            Err(e) => {
                eprintln!("{}", tr!("Échec : {}", "Failed: {}", e));
                std::process::exit(1);
            }
        }
        return;
    }

    let mut opts = ProbeOptions {
        demo: config.demo_devices,
        prefer_bridges: config.prefer_bridges,
        aggressive: config.aggressive_probe,
    };
    if has("--demo") {
        opts.demo = true;
    }

    if has("--list") {
        list(opts);
        return;
    }
    if has("--check-update") {
        match update::check() {
            Ok(update::Check::UpToDate(v)) => println!(
                "{}",
                tr!(
                    "À jour (dernière version publiée : {})",
                    "Up to date (latest published: {})",
                    v
                )
            ),
            Ok(update::Check::Available(r)) => println!(
                "{}",
                tr!(
                    "Nouvelle version {} : {}",
                    "New version {}: {}",
                    r.version,
                    r.page
                )
            ),
            Err(e) => {
                eprintln!(
                    "{}",
                    tr!("Vérification impossible : {}", "Check failed: {}", e)
                );
                std::process::exit(1);
            }
        }
        return;
    }
    // One instance only: a second launch just brings the first window back.
    if system::single_instance(|| {
        let _ = slint::invoke_from_event_loop(ui::show_window);
    })
    .is_none()
    {
        println!(
            "{}",
            tr!(
                "OpenMKey est déjà lancé : affichage de sa fenêtre.",
                "OpenMKey is already running: showing its window."
            )
        );
        return;
    }
    system::refresh_entries();

    // Hidden window = destroyed window: its renderer and GPU memory are released.
    std::env::set_var("SLINT_DESTROY_WINDOW_ON_HIDE", "1");
    // Started hidden (session autostart, or the window was closed to the tray): "tray-only"
    // mode. No GPU driver is loaded at all; showing the window starts the full interface again
    // (see ui::show_window). This keeps a background OpenMKey around 40 MiB.
    let background = config.keep_in_background
        && config.onboarded
        && ((has("--background") && config.start_hidden) || has("--tray"));
    ui::set_tray_only(background, &args);
    let custom_bar =
        config.custom_titlebar && std::env::var_os("OPENMKEY_NO_CUSTOM_TITLEBAR").is_none();
    let renderer = select_backend(has("--software") || background, custom_bar);
    log::info!("renderer: {renderer}");
    // The application id is set in the window attributes hook (Wayland app_id and both parts
    // of the X11 WM_CLASS); slint::set_xdg_app_id would leave the WM_CLASS instance empty.

    let window = match AppWindow::new() {
        Ok(w) => w,
        Err(e) => {
            eprintln!(
                "{}",
                tr!(
                    "Erreur fatale : {}. Une session graphique X11 ou Wayland est requise.",
                    "Fatal error: {}. An X11 or Wayland session is required.",
                    e
                )
            );
            std::process::exit(1)
        }
    };
    apply_language(&config.language);
    window.global::<App>().set_custom_titlebar(custom_bar);

    let mut cfg = config;
    cfg.demo_devices = opts.demo;
    let onboarded = cfg.onboarded;
    let config = Arc::new(Mutex::new(cfg));
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (ev_tx, ev_rx) = mpsc::channel();
    let _ctx = ui::install(&window, cmd_tx.clone(), ev_rx, config.clone());
    worker::Worker::spawn(cmd_rx, ev_tx, cmd_tx, ui::notify, config, opts);
    window.window().on_close_requested(ui::on_close);
    ui::watch_window(&window);
    desktop_theme::watch(|| {
        let _ = slint::invoke_from_event_loop(ui::follow_desktop_theme);
    });
    ui::start_onboarding_if_needed(has("--setup") || !onboarded);
    if has("--after-update") {
        ui::toast(tr!(
            "OpenMKey a été mis à jour en version {}",
            "OpenMKey was updated to version {}",
            VERSION
        ));
    }
    if !background {
        if let Err(e) = window.show() {
            // The GPU path could not open a window (broken driver): start again with the
            // software renderer, once.
            if renderer != "software" && std::env::var_os("OPENMKEY_RENDERER_RETRY").is_none() {
                eprintln!("{e}: software rendering");
                use std::os::unix::process::CommandExt;
                let exe = std::env::current_exe().unwrap_or_else(|_| "openmkey".into());
                let err = std::process::Command::new(exe)
                    .args(&args)
                    .env("OPENMKEY_RENDERER", "software")
                    .env("OPENMKEY_RENDERER_RETRY", "1")
                    .exec();
                eprintln!("{err}");
            }
            std::process::exit(1);
        }
        let (w, h) = std::env::var("OPENMKEY_GEOMETRY")
            .ok()
            .and_then(|g| {
                g.split_once('x')
                    .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
            })
            .unwrap_or((1320.0, 880.0));
        window.window().set_size(slint::LogicalSize::new(w, h));
    }
    slint::run_event_loop_until_quit().expect("event loop");
    let _ = window.hide();
}

fn list(opts: ProbeOptions) {
    // `openmkey --list | head` must end quietly instead of panicking on a closed pipe.
    // SAFETY: restoring the default SIGPIPE action in a short-lived CLI path.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let mut mgr = DeviceManager::new(opts);
    if let Some(e) = &mgr.hid_error {
        eprintln!("hidapi: {e}");
    }
    mgr.refresh();
    println!(
        "{}\n",
        tr!(
            "{} interface(s) HID, {} périphérique(s) géré(s)",
            "{} HID interface(s), {} managed device(s)",
            mgr.interfaces.len(),
            mgr.devices.len()
        )
    );
    for d in mgr.devices.iter_mut() {
        let i = d.info().clone();
        let c = d.capabilities().clone();
        println!(
            "● {} — {} [{}] {} · {}",
            i.name,
            i.vendor,
            i.vidpid(),
            i.driver,
            i.support.label()
        );
        let mut feats = vec![];
        if let Some(dp) = &c.dpi {
            feats.push(tr!(
                "DPI {}–{} ×{} paliers{}",
                "DPI {}–{} ×{} stages{}",
                dp.min,
                dp.max,
                dp.max_stages,
                if dp.independent_xy { " X/Y" } else { "" }
            ));
        }
        if !c.polling_rates.is_empty() {
            feats.push(format!("polling {:?} Hz", c.polling_rates));
        }
        if c.lod.is_some() {
            feats.push("LOD".into());
        }
        if c.motion_sync {
            feats.push("Motion Sync".into());
        }
        if c.debounce.is_some() {
            feats.push("debounce".into());
        }
        if c.battery {
            feats.push(tr!("batterie", "battery").into());
        }
        if c.sensor_led {
            feats.push(tr!("LED du capteur", "sensor LED").into());
        }
        if c.keyboard.is_some() {
            feats.push("keymap".into());
        }
        println!(
            "  {}",
            if feats.is_empty() {
                tr!("(lecture seule)", "(read-only)").into()
            } else {
                feats.join(" · ")
            }
        );
        match d.read_state() {
            Ok(s) => {
                if !s.dpi_stages.is_empty() {
                    println!(
                        "  {} {:?}, {} {}, polling {:?}, {} {:?}",
                        tr!("état : paliers", "state: stages"),
                        s.dpi_stages.iter().map(|x| x.x).collect::<Vec<_>>(),
                        tr!("actif", "active"),
                        s.active_stage + 1,
                        s.polling_hz,
                        tr!("batterie", "battery"),
                        s.battery.map(|b| b.percent)
                    );
                }
            }
            Err(e) => println!("  {} {e}", tr!("lecture :", "read:")),
        }
        for n in &i.notes {
            println!("  · {n}");
        }
    }
    if mgr.devices.is_empty() {
        let denied = udev::inaccessible_hidraw();
        if denied > 0 {
            println!(
                "{}",
                tr!(
                    "{} nœud(s) hidraw inaccessible(s) : lancez `openmkey --install-udev`.",
                    "{} hidraw node(s) not accessible: run `openmkey --install-udev`.",
                    denied
                )
            );
        }
    }
}

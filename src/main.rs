//! Nácar: historial del portapapeles que sabe qué copiaste y en qué otras formas pegarlo.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod forms;
mod history;
mod i18n;
mod install;
mod material;
mod ocr;
mod pearl;
mod platform;
mod queue;
mod store;
mod typegen;
mod update;
mod view;

use std::time::Duration;

use history::{Item, State};
use i18n::tr;
use rune::{
    App, AppSpec, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx, WindowOptions,
};

pub const TITLE: &str = "Nácar";
const SHORTCUT: &str = "ctrl+alt+v";

static FONTS: [&[u8]; 2] =
    [include_bytes!("../assets/fonts/InstrumentSans.ttf"), include_bytes!("../assets/fonts/RedHatMono.ttf")];

/// Con la ventana a la vista el nácar respira a 30 cuadros por segundo; oculta no se dibuja nada.
/// El reloj viaja en el estado: un cuadro por timer sin cambios no se dibuja, y el fondo
/// quedaba quieto en cuanto el puntero dejaba de moverse.
fn tick(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    if !s.is_open {
        return false;
    }
    tx.wake_after(Duration::from_millis(33));
    s.clock = t as f32;
    true
}

fn main() {
    // Con `--snap`, `--script` y parientes Rune corre sin ventana: no se toca el sistema.
    let headless = std::env::args().any(|a| matches!(a.as_str(), "--snap" | "--tree" | "--script" | "--help"));
    if headless {
        platform::without_user_data();
    }
    // Abierta desde fuera de su carpeta, se instala y sigue desde allá; también desinstala.
    if !headless && install::handle_startup() {
        return;
    }
    if !headless && !rune::single_instance("dev.nacar.app") {
        return;
    }

    let spec = AppSpec::<State> {
        min_size: Some((10.0, 10.0)),
        poll: Some(tick),
        on_key: Some(view::on_key),
        fonts: &FONTS,
        families: (view::SANS, view::MONO),
        scenes: &[
            ("sample", State::sample),
            ("color", |s| {
                s.sample();
                s.select(0);
            }),
            ("link", |s| {
                s.sample();
                s.select(2);
            }),
            ("types", |s| {
                s.sample();
                s.cycle_form(3);
            }),
            ("token", |s| {
                s.sample();
                s.select(3);
            }),
            ("expanded", |s| {
                s.sample();
                s.cycle_form(1);
                s.expanded = true;
            }),
            ("settings", |s| {
                s.sample();
                s.settings_open = true;
            }),
            ("image", State::sample_image),
            ("queue", |s| {
                s.sample();
                for n in [4, 3] {
                    s.select(n);
                    s.toggle_queued();
                }
            }),
            ("update", |s| {
                s.sample();
                s.update = update::Update::Available(update::Release {
                    version: "0.4.0".into(),
                    url: String::new(),
                    size: 1,
                    sha256: None,
                });
            }),
            ("calculation", |s| {
                s.sample();
                s.search = rune::TextEdit::new("12990*1.19");
                s.filter();
            }),
        ],
        ..AppSpec::new(TITLE, view::WINDOW, State::default, view::view)
    };
    let options = WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(true)
        .visible(false)
        .resizable(false)
        .windows(|w| w.tool_window(true));

    let app = App::new(spec)
        .window_options(options)
        .srgb_blend(true)
        .keep_running()
        .compositor(material::NacreMaterial::default())
        .on_focus(|s: &mut State, has_focus, _| s.focus_changed(has_focus));
    let handle = app.handle();
    let own = handle.clone();
    let settings = platform::load_settings();
    let prefs = settings.clone();
    let mut app = app.init(move || {
        let mut s = State::default();
        s.position = prefs.position;
        // Las capturas usan los ajustes de fábrica: nunca escriben sobre lo guardado de verdad.
        s.prefs = if headless { platform::Settings::default() } else { prefs };
        s.handle = Some(own.clone());
        if !headless {
            s.load_saved();
        }
        s
    });

    if !headless {
        app = app.global_shortcut(SHORTCUT, |s: &mut State, _| s.open());
        let h = handle.clone();
        platform::listen(move |clip| {
            if let Some(item) = Item::from_clip(clip) {
                h.update(move |s, _| s.save(item));
            }
        });
        let h = handle.clone();
        platform::on_win_v(move || h.update(|s, _| s.open()));
        platform::capture_win_v(settings.win_v);
        platform::set_start_with_windows(settings.start_with_windows);
        update::ENABLED.store(settings.check_updates, std::sync::atomic::Ordering::Relaxed);
        update::watch(handle.clone());
        std::mem::forget(tray(handle));
    }
    app.run();
}

fn menu() -> Vec<TrayItem> {
    vec![
        TrayItem::action("open", tr("Abrir (Ctrl + Alt + V)", "Open (Ctrl + Alt + V)")),
        TrayItem::action("settings", tr("Configuración…", "Settings…")),
        TrayItem::action("search-update", tr("Buscar actualización", "Check for updates")),
        TrayItem::action("center", tr("Volver al centro", "Reset position")),
        TrayItem::Separator,
        TrayItem::action("clear", tr("Vaciar historial", "Clear history")),
        TrayItem::action("uninstall", tr("Desinstalar…", "Uninstall…")),
        TrayItem::action("quit", tr("Salir", "Quit")),
    ]
}

fn tray(handle: rune::AppHandle<State>) -> Option<Tray> {
    let spec = TraySpec::new("dev.nacar.app", "Nácar", tray_icon(32)).tooltip("Nácar").menu(menu());
    Tray::new(spec, move |ev| match ev {
        TrayEvent::Activate { .. } => handle.update(|s, _| s.open()),
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => handle.update(|s, _| s.open()),
            "settings" => handle.update(|s, _| s.open_settings()),
            "search-update" => handle.update(|s, _| {
                s.open_settings();
                s.search_update();
            }),
            "center" => handle.update(|s, _| s.recenter()),
            "clear" => handle.update(|s, _| s.clear()),
            "uninstall" => {
                if install::uninstall() {
                    handle.quit();
                }
            }
            "quit" => handle.quit(),
            _ => {}
        },
        _ => {}
    })
    .ok()
}

fn tray_icon(side: u32) -> TrayIcon {
    TrayIcon::rgba(side, side, pearl::pearl_rgba(side))
}

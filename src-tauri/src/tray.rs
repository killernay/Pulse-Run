//! Menu-bar tray: today's readiness, "Sync now", "Open Pulse Run", "Quit", labelled in the
//! `ui_language` setting and rebuilt when [`EVENT_LANGUAGE`] reports a change.

use std::sync::PoisonError;

use ai::Lang;
use chrono::Local;
use pulse_core::exercise::readiness_level;
use pulse_core::num::fmt_g;
use pulse_core::source::GARMIN;
use store::Store;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Listener, Manager, Wry};

use crate::state::AppState;
use crate::sync_task;

const TRAY_ICON: &[u8] = include_bytes!("../icons/tray.png");
const TRAY_ID: &str = "pulse-run";
/// Emitted with the new language code after `ui_language_set` saves it.
pub const EVENT_LANGUAGE: &str = "ui://language";

/// Fixed tray labels.
struct Labels {
    sync: &'static str,
    open: &'static str,
    quit: &'static str,
}

fn labels(lang: Lang) -> Labels {
    match lang {
        Lang::Th => Labels {
            sync: "Sync ตอนนี้",
            open: "เปิด Pulse Run",
            quit: "ออก",
        },
        Lang::En => Labels {
            sync: "Sync now",
            open: "Open Pulse Run",
            quit: "Quit",
        },
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let menu = menu(app)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::from_bytes(TRAY_ICON)?)
        .icon_as_template(true)
        .tooltip("Pulse Run")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "sync" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    sync_task::start(app).await;
                });
            }
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    let handle = app.clone();
    app.listen_any(EVENT_LANGUAGE, move |_| relabel(&handle));
    Ok(())
}

/// The tray menu in the saved language; remembers its readiness item for [`refresh`].
fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let state = app.state::<AppState>();
    let (lang, text) = {
        let store = state.store();
        let lang = Lang::load(&store);
        (lang, readiness_text(&store, lang))
    };
    let l = labels(lang);
    let readiness = MenuItem::with_id(app, "readiness", text, false, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", l.sync, true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", l.open, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", l.quit, true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &readiness,
            &PredefinedMenuItem::separator(app)?,
            &sync,
            &open,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    *state
        .tray_readiness
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(readiness);
    Ok(menu)
}

/// Rebuilds the menu in the current `ui_language`.
fn relabel(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    match menu(app) {
        Ok(m) => {
            if let Err(e) = tray.set_menu(Some(m)) {
                eprintln!("pulse-run: tray relabel failed: {e}");
            }
        }
        Err(e) => eprintln!("pulse-run: tray menu rebuild failed: {e}"),
    }
}

/// Updates the readiness line from the store.
pub fn refresh(app: &AppHandle) {
    let state = app.state::<AppState>();
    let text = {
        let store = state.store();
        readiness_text(&store, Lang::load(&store))
    };
    if let Some(item) = state
        .tray_readiness
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
    {
        let _ = item.set_text(text);
    }
}

/// `Readiness วันนี้ 38 · LOW · ฟื้นตัว 20.8 ชม.` / `Today's readiness 38 · LOW · recovery 20.8 h`.
fn readiness_text(store: &Store, lang: Lang) -> String {
    let day = Local::now().date_naive().format("%Y-%m-%d").to_string();
    let today = |metric: &str| {
        store
            .metrics_range(metric, Some(GARMIN), &day, &day)
            .ok()
            .and_then(|v| v.into_iter().next())
            .map(|m| m.value)
    };
    match today("training_readiness") {
        Some(score) => {
            let level = readiness_level(score);
            let mut s = match lang {
                Lang::Th => format!("Readiness วันนี้ {score:.0} · {level}"),
                Lang::En => format!("Today's readiness {score:.0} · {level}"),
            };
            if let Some(h) = today("recovery_hours").filter(|h| *h > 0.0) {
                match lang {
                    Lang::Th => s.push_str(&format!(" · ฟื้นตัว {} ชม.", fmt_g(h))),
                    Lang::En => s.push_str(&format!(" · recovery {} h", fmt_g(h))),
                }
            }
            s
        }
        None => match lang {
            Lang::Th => "Readiness วันนี้: ยังไม่มีข้อมูล".into(),
            Lang::En => "Today's readiness: no data yet".into(),
        },
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_line_and_labels_follow_the_language() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(readiness_text(&store, Lang::Th), "Readiness วันนี้: ยังไม่มีข้อมูล");
        assert_eq!(
            readiness_text(&store, Lang::En),
            "Today's readiness: no data yet"
        );
        assert_eq!(labels(Lang::Th).quit, "ออก");
        assert_eq!(labels(Lang::En).sync, "Sync now");
    }
}

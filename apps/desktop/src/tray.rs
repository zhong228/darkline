//! The Windows system tray icon. Keeping a live status icon in the notification
//! area makes the installed app visible at all times and gives a one-click way
//! back to the window; the app's own icon is reused so the two match.

use reader_i18n::t;
use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

/// Install the tray icon, bound to the app's window handle. Kept alive by the
/// caller for the whole run; dropping it removes the icon.
fn report(msg: &str) {
    if let Some(dir) = std::env::var_os("TEMP") {
        let _ = std::fs::write(std::path::Path::new(&dir).join("jianji-tray.log"), msg);
    }
}

pub fn install(handle: Option<rune::AppHandle<crate::App>>) -> Option<Tray> {
    let icon = match TrayIcon::from_png(include_bytes!("../assets/icon/png/icon-32.png")) {
        Ok(icon) => icon,
        Err(e) => { report(&format!("icon error: {e}")); return None; }
    };
    let spec = TraySpec::new(crate::brand::BUNDLE_ID, crate::brand::NAME, icon)
        .tooltip(crate::brand::NAME.to_string())
        .menu(vec![
            TrayItem::Action { id: "show".into(), label: t::tray_show().into(), enabled: true },
            TrayItem::Separator,
            TrayItem::Action { id: "quit".into(), label: t::tray_quit().into(), enabled: true },
        ]);
    let h = handle.clone();
    let tray = Tray::new(spec, move |event| {
        let Some(h) = &h else { return };
        match event {
            TrayEvent::Activate { .. } => {
                h.show();
                h.focus();
            }
            TrayEvent::Menu(id) => match id.as_str() {
                "show" => {
                    h.show();
                    h.focus();
                }
                "quit" => h.quit(),
                _ => {}
            },
            TrayEvent::HostChanged(shown) => {
                report(&format!("host_shown={shown}"));
            }
            _ => {}
        }
    });
    match &tray {
        Ok(_) => report("installed"),
        Err(e) => report(&format!("new error: {e}")),
    }
    tray.ok()
}

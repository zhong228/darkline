//! The WPS-style ribbon: a row of tabs above the toolbar, each tab showing its commands
//! as labelled buttons in one place, so every action is visible without hunting through menus.
//! It reuses the one command table (`commands.rs`), so a ribbon button runs exactly what the
//! menu, palette and shortcut run. The ribbon adds no PDF logic: it is only a different way to
//! reach the same commands. Ids here are the real command ids from `commands.rs`; unknown ones
//! are skipped, so a rename never breaks the ribbon.

use crate::app::App;
use crate::commands::{self, Command};
use rune::{El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

/// One tab: its name and the command ids shown on it, in order.
struct Tab {
    name: &'static str,
    ids: &'static [&'static str],
}

/// WPS-like tabs, mapped onto the commands this app already has, in WPS's order.
const TABS: &[Tab] = &[
    Tab { name: "开始", ids: &["highlight", "note", "draw", "underline", "strike-through", "edit-text", "scan-edit", "text-box", "remove-last-mark", "sign", "stamps", "copy-text-box"] },
    Tab { name: "插入", ids: &["image", "header-footer", "number", "insert", "scan", "bookmark", "place-text-box", "snapshot", "take-snapshot"] },
    Tab { name: "编辑", ids: &["edit-text", "text-box", "image", "crop", "redact", "flatten", "remove-watermarks", "remove-metadata", "convert-to-greyscale", "repair-accessibility", "arrange-on-sheets"] },
    Tab { name: "页面", ids: &["insert", "delete-selected", "extract", "split", "crop", "rotate-left", "rotate-right", "cover-page", "single-page", "two-pages", "page-grid", "reverse-pages", "add-margins", "trim-margins", "make-booklet"] },
    Tab { name: "批注", ids: &["note", "highlight", "show-notes", "next-note", "previous-note", "show-annotation-counts", "copy-text-box", "text-box"] },
    Tab { name: "工具", ids: &["print", "properties", "check-accessibility", "show-size-breakdown", "show-fonts", "show-colour-spaces", "show-attachments", "show-page-boxes"] },
    Tab { name: "保护", ids: &["encrypt", "restrict-permissions", "sign", "signatures", "show-security", "redact", "remove-metadata", "flatten"] },
    Tab { name: "转换", ids: &["export-images", "export-embedded-images", "save-as-pdfa", "print", "snapshot", "merge-pdfs", "create-pdf-from-images", "reduce"] },
    Tab { name: "扫描件", ids: &["scan", "rescan-pages", "stop-scanning"] },
];

/// The ribbon's height: the tab row plus two rows of commands and its hairline.
pub(crate) const RIBBON_H: f32 = 128.0;

fn command(id: &str) -> Option<&'static Command> {
    commands::all().iter().find(|c| c.id() == id)
}

/// A command as a labelled ribbon button, when it can run now. Hidden rather than greyed out
/// (DESIGN.md: no disabled buttons).
fn button(s: &App, k: &Kit, id: &str) -> Option<El> {
    let c = command(id)?;
    if !c.is_command() || !c.is_enabled(s) {
        return None;
    }
    let name = c.name();
    let keys = crate::keymap::label(id);
    let mut b = Button::new(name.clone())
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(name)
        .shortcut(keys)
        .on_press(move |s: &mut App, tx: &mut Tx| c.run(s, tx));
    if let Some((_, glyph)) = c.tool {
        b = b.icon(glyph);
    }
    Some(b.build(k).key(format!("ribbon-{id}")).preserve_focus_on_press(true))
}

/// The ribbon: tabs and the active tab's commands, or nothing with no document open.
pub fn ribbon(s: &App, k: &Kit) -> Option<El> {
    if !s.tab().is_some_and(|t| t.error.is_none() && t.doc.is_some()) {
        return None;
    }
    let active = s.ribbon_tab.min(TABS.len() - 1);
    let tabs = row()
        .key("ribbon-tabs")
        .gap(2.0)
        .center_y()
        .px(6.0)
        .children(TABS.iter().enumerate().map(|(i, tab)| {
            let name = tab.name;
            Button::new(name)
                .variant(if i == active { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
                .control_size(ControlSize::Large)
                .on_press(move |s: &mut App| s.ribbon_tab = i)
                .build(k)
                .key(format!("ribbon-tab-{i}"))
                .preserve_focus_on_press(true)
        }));
    // Two rows of tools so more actions stay visible at once.
    let ids = TABS[active].ids;
    let split = (ids.len() + 1) / 2;
    let row1 = row().key("ribbon-tools-1").gap(2.0).center_y().px(10.0)
        .children(ids[..split].iter().filter_map(|id| button(s, k, id)));
    let row2 = row().key("ribbon-tools-2").gap(2.0).center_y().px(10.0)
        .children(ids[split..].iter().filter_map(|id| button(s, k, id)));
    Some(
        col()
            .key("ribbon")
            .role("banner")
            .w_full()
            .h(RIBBON_H)
            .child(tabs)
            .child(row1)
            .child(row2)
            .child(el().key("ribbon-rule").w_full().h(1.0).fill(k.c.border_muted)),
    )
}

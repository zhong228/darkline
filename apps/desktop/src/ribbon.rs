//! The WPS-style ribbon: a row of tabs above the toolbar, each tab showing its commands
//! as labelled buttons in one place. It reuses the one command table (`commands.rs`), so a
//! ribbon button runs exactly what the menu, palette and shortcut run. The ribbon adds no
//! PDF logic: it is only a different way to reach the same commands.

use crate::app::App;
use crate::commands::{self, Command};
use rune::{El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

/// One tab: its name and the command ids shown on it, in order.
struct Tab {
    name: &'static str,
    ids: &'static [&'static str],
}

/// WPS-like tabs, mapped onto the commands this app already has.
const TABS: &[Tab] = &[
    Tab { name: "开始", ids: &["select", "highlight", "note", "draw", "underline", "strike-through", "edit-text", "text-box", "remove-last-mark", "sign", "stamps"] },
    Tab { name: "插入", ids: &["image", "header-footer", "number", "insert", "scan", "bookmark"] },
    Tab { name: "批注", ids: &["note", "highlight", "show-notes", "next-note", "previous-note", "show-annotation-counts"] },
    Tab { name: "页面", ids: &["crop", "rotate-left", "rotate-right", "extract", "split", "reverse-pages", "delete-selected", "insert"] },
    Tab { name: "编辑", ids: &["reduce", "flatten", "redact", "convert-to-greyscale", "remove-watermarks", "remove-metadata", "repair-accessibility"] },
    Tab { name: "视图", ids: &["single-page", "two-pages", "page-grid", "cover-page", "right-to-left", "find", "notes", "split-view"] },
    Tab { name: "保护", ids: &["encrypt", "restrict-permissions", "sign", "verify", "show-security", "signatures"] },
    Tab { name: "转换", ids: &["export-images", "export-embedded-images", "save-as-pdfa", "print", "snapshot", "merge-pdfs"] },
];

/// The ribbon's height: the tab row plus one row of commands and its hairline.
pub(crate) const RIBBON_H: f32 = 74.0;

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
                .variant(if i == active { ButtonVariant::Filled } else { ButtonVariant::GhostMuted })
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut App| s.ribbon_tab = i)
                .build(k)
                .key(format!("ribbon-tab-{i}"))
                .preserve_focus_on_press(true)
        }));
    let tools = row()
        .key("ribbon-tools")
        .gap(2.0)
        .center_y()
        .px(10.0)
        .children(TABS[active].ids.iter().filter_map(|id| button(s, k, id)));
    Some(
        col()
            .key("ribbon")
            .role("banner")
            .w_full()
            .h(RIBBON_H)
            .child(tabs)
            .child(tools)
            .child(el().key("ribbon-rule").w_full().h(1.0).fill(k.c.border_muted)),
    )
}

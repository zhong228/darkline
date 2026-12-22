//! The WPS-style ribbon: a row of tabs above the document, each tab showing its commands as a
//! single, tidy band of labelled buttons grouped by what they do. It reuses the one command table
//! (`commands.rs`), so a ribbon button runs exactly what the menu, palette and shortcut run. The
//! ribbon adds no PDF logic: ids here are the real command ids; unknown ones are skipped.

use crate::app::App;
use crate::commands::{self, Command};
use rune::{El, Tx, col, el, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

/// A tab: its name and its commands in semantic groups (a vertical rule between groups).
struct Tab {
    name: &'static str,
    groups: &'static [&'static [&'static str]],
}

/// WPS-like tabs, in WPS's order, mapped onto the commands this app actually has.
const TABS: &[Tab] = &[
    Tab { name: "开始", groups: &[
        &["edit-text", "scan-edit", "text-box", "copy-text-box"],
        &["highlight", "underline", "strike-through", "note"],
        &["draw", "remove-last-mark", "sign", "stamps"],
    ]},
    Tab { name: "插入", groups: &[
        &["image", "scan", "snapshot", "take-snapshot"],
        &["header-footer", "number", "bookmark", "place-text-box", "insert"],
    ]},
    Tab { name: "编辑", groups: &[
        &["edit-text", "text-box", "image", "crop", "redact"],
        &["flatten", "remove-watermarks", "remove-metadata", "convert-to-greyscale", "repair-accessibility", "arrange-on-sheets"],
    ]},
    Tab { name: "页面", groups: &[
        &["insert", "delete-selected", "extract", "split", "make-booklet"],
        &["crop", "rotate-left", "rotate-right", "reverse-pages", "cover-page", "add-margins", "trim-margins"],
        &["single-page", "two-pages", "page-grid"],
    ]},
    Tab { name: "批注", groups: &[
        &["note", "highlight", "text-box"],
        &["show-notes", "next-note", "previous-note", "show-annotation-counts"],
    ]},
    Tab { name: "工具", groups: &[
        &["print", "properties", "check-accessibility"],
        &["show-size-breakdown", "show-fonts", "show-colour-spaces", "show-attachments", "show-page-boxes"],
    ]},
    Tab { name: "保护", groups: &[
        &["encrypt", "restrict-permissions", "redact", "flatten"],
        &["sign", "signatures", "show-security", "remove-metadata"],
    ]},
    Tab { name: "转换", groups: &[
        &["export-images", "export-embedded-images", "save-as-pdfa", "snapshot"],
        &["merge-pdfs", "create-pdf-from-images", "reduce", "print"],
    ]},
    Tab { name: "扫描件", groups: &[
        &["scan", "rescan-pages", "stop-scanning"],
    ]},
];

/// The ribbon's height: a tab row, one band of commands, and rules.
pub(crate) const RIBBON_H: f32 = 96.0;

fn command(id: &str) -> Option<&'static Command> {
    commands::all().iter().find(|c| c.id() == id)
}

/// A command as a labelled ribbon button, when it can run now. Hidden, not greyed out.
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

/// A thin vertical rule between groups, inset from the band's top and bottom.
fn rule(k: &Kit, key: &str) -> El {
    el().key(key).w(1.0).h(28.0).mx(8.0).radius(0.5).fill(k.c.border_muted)
}

/// The ribbon: tabs and the active tab's grouped commands, or nothing with no document open.
pub fn ribbon(s: &App, k: &Kit) -> Option<El> {
    if !s.tab().is_some_and(|t| t.error.is_none() && t.doc.is_some()) {
        return None;
    }
    let active = s.ribbon_tab.min(TABS.len() - 1);
    // Tabs: quiet text, the active one marked with an accent rule underneath.
    let tabs = row()
        .key("ribbon-tabs")
        .gap(6.0)
        .center_y()
        .px(14.0)
        .children(TABS.iter().enumerate().map(|(i, tab)| {
            let name = tab.name;
            col().key(format!("ribbon-tab-{i}"))
                .gap(3.0)
                .items_center()
                .child(
                    el().key(format!("ribbon-tab-label-{i}"))
                        .on_press(move |s: &mut App| s.ribbon_tab = i)
                        .child(rune::text(name)
                            .font(if i == active { k.ty.ui_medium } else { k.ty.ui })
                            .color(if i == active { k.c.text_base } else { k.c.text_muted }))
                        .px(4.0)
                        .py(2.0)
                )
                .child(el().key(format!("ribbon-tab-mark-{i}")).w(20.0).h(2.0).radius(1.0)
                    .fill(if i == active { k.c.bg_accent } else { k.c.bg_base.transparent() }))
        }));
    // One band of commands, grouped with vertical rules.
    let mut band = row().key("ribbon-band").gap(2.0).center_y().px(12.0).py(4.0);
    let groups = TABS[active].groups;
    for (gi, group) in groups.iter().enumerate() {
        if gi > 0 {
            band = band.child(rule(k, &format!("ribbon-rule-{gi}")));
        }
        band = band.children(group.iter().filter_map(|id| button(s, k, id)));
    }
    Some(
        col()
            .key("ribbon")
            .role("banner")
            .w_full()
            .h(RIBBON_H)
            .child(tabs)
            .child(el().key("ribbon-tab-rule").w_full().h(1.0).mt(2.0).fill(k.c.border_muted))
            .child(band)
            .child(el().key("ribbon-foot-rule").w_full().h(1.0).fill(k.c.border_muted)),
    )
}

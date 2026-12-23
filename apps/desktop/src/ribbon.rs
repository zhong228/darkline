//! The WPS-style ribbon: a row of tabs above the document, each tab showing its commands as
//! tidy groups with a small caption, so every action is visible without hunting through menus and
//! nothing overflows the window. It reuses the one command table (`commands.rs`), so a ribbon
//! button runs exactly what the menu, palette and shortcut run. Ids are real command ids; unknown
//! ones are skipped.

use crate::app::App;
use crate::commands::{self, Command};
use rune::{El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

/// A group of commands under one caption.
struct Group {
    name: &'static str,
    ids: &'static [&'static str],
}

/// A tab: its name and its groups.
struct Tab {
    name: &'static str,
    groups: &'static [Group],
}

/// WPS-like tabs, in WPS's order, mapped onto the commands this app actually has.
const TABS: &[Tab] = &[
    Tab { name: "开始", groups: &[
        Group { name: "编辑文字", ids: &["edit-text", "scan-edit", "text-box", "copy-text-box", "edit-text-box"] },
        Group { name: "标注", ids: &["highlight", "underline", "strike-through", "note"] },
        Group { name: "绘图与印章", ids: &["draw", "remove-last-mark", "sign", "stamps", "stamp"] },
    ]},
    Tab { name: "插入", groups: &[
        Group { name: "插入对象", ids: &["image", "scan", "snapshot", "take-snapshot", "snapshot-copy"] },
        Group { name: "页眉页脚", ids: &["header-footer", "number", "bookmark", "place-text-box", "insert"] },
    ]},
    Tab { name: "编辑", groups: &[
        Group { name: "内容", ids: &["edit-text", "text-box", "image", "crop", "redact"] },
        Group { name: "清理与处理", ids: &["flatten", "flatten-forms-and-markup", "remove-watermarks", "remove-metadata", "convert-to-greyscale", "repair-accessibility", "arrange-on-sheets"] },
    ]},
    Tab { name: "页面", groups: &[
        Group { name: "页面组织", ids: &["insert", "delete-selected", "extract", "split", "make-booklet", "interleave", "interleave-reversed", "deinterleave", "select-odd-pages", "select-even-pages"] },
        Group { name: "旋转与裁剪", ids: &["crop", "rotate-left", "rotate-right", "reverse-pages", "cover-page", "add-margins", "trim-margins"] },
        Group { name: "视图", ids: &["single-page", "two-pages", "page-grid", "split-view", "dark-pages", "right-to-left"] },
    ]},
    Tab { name: "批注", groups: &[
        Group { name: "添加批注", ids: &["note", "highlight", "text-box"] },
        Group { name: "管理批注", ids: &["show-notes", "notes", "next-note", "previous-note", "show-annotation-counts"] },
    ]},
    Tab { name: "工具", groups: &[
        Group { name: "文档", ids: &["print", "save-as-pdf", "save-repaired-copy", "properties", "check-accessibility", "outline-generate", "back", "forward"] },
        Group { name: "检查", ids: &["show-size-breakdown", "show-fonts", "show-colour-spaces", "show-attachments", "show-page-boxes"] },
    ]},
    Tab { name: "保护", groups: &[
        Group { name: "加密与擦除", ids: &["encrypt", "restrict-permissions", "redact", "flatten"] },
        Group { name: "签名", ids: &["sign", "signatures", "show-security", "remove-metadata"] },
    ]},
    Tab { name: "转换", groups: &[
        Group { name: "导出", ids: &["export-images", "export-embedded-images", "save-as-pdfa", "save-as-pdf", "snapshot"] },
        Group { name: "合并与优化", ids: &["merge-pdfs", "create-pdf-from-images", "reduce", "print"] },
    ]},
    Tab { name: "扫描件", groups: &[
        Group { name: "点字编辑", ids: &["scan-edit", "recognize-page", "rescan-pages", "edit-text", "text-box", "redact"] },
        Group { name: "扫描", ids: &["scan", "stop-scanning", "image"] },
    ]},
];

pub(crate) const RIBBON_H: f32 = 112.0;

fn command(id: &str) -> Option<&'static Command> {
    commands::all().iter().find(|c| c.id() == id)
}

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

fn rule(k: &Kit, key: &str) -> El {
    el().key(key).w(1.0).h(44.0).mx(10.0).radius(0.5).fill(k.c.border_muted)
}

/// One group: caption above a wrapped row of buttons.
fn group(s: &App, k: &Kit, g: &Group, gi: usize) -> Option<El> {
    let buttons: Vec<El> = g.ids.iter().filter_map(|id| button(s, k, id)).collect();
    if buttons.is_empty() { return None; }
    Some(
        col().key(format!("ribbon-group-{gi}")).gap(2.0)
            .child(text(g.name).font(k.ty.small).color(k.c.text_muted).px(2.0))
            .child(row().gap(2.0).center_y().flex_wrap().children(buttons)),
    )
}

/// The ribbon: tabs and the active tab's groups, wrapping so nothing overflows.
pub fn ribbon(s: &App, k: &Kit) -> Option<El> {
    if !s.tab().is_some_and(|t| t.error.is_none() && t.doc.is_some()) {
        return None;
    }
    let active = s.ribbon_tab.min(TABS.len() - 1);
    let tabs = row()
        .key("ribbon-tabs")
        .gap(4.0)
        .center_y()
        .px(14.0)
        .children(TABS.iter().enumerate().map(|(i, tab)| {
            Button::new(tab.name)
                .variant(if i == active { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
                .control_size(ControlSize::Large)
                .on_press(move |s: &mut App| s.ribbon_tab = i)
                .build(k)
                .key(format!("ribbon-tab-{i}"))
                .preserve_focus_on_press(true)
        }));
    let mut band = row().key("ribbon-band").gap(2.0).items_start().px(12.0).py(4.0).flex_wrap();
    let groups = TABS[active].groups;
    for (gi, g) in groups.iter().enumerate() {
        if gi > 0 { band = band.child(rule(k, &format!("ribbon-rule-{gi}"))); }
        if let Some(e) = group(s, k, g, gi) { band = band.child(e); }
    }
    Some(
        col()
            .key("ribbon")
            .role("banner")
            .w_full()
            .min_h(RIBBON_H)
            .child(tabs)
            .child(el().key("ribbon-tab-rule").w_full().h(1.0).mt(2.0).fill(k.c.border_muted))
            .child(band)
            .child(el().key("ribbon-foot-rule").w_full().h(1.0).fill(k.c.border_muted)),
    )
}

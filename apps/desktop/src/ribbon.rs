//! The WPS-style ribbon: every command is a tidy icon-over-label tile (like WPS / Feishu
//! Documents), grouped under small captions, each command appearing in exactly one tab. It reuses
//! the one command table (`commands.rs`), so a ribbon button runs exactly what the menu, palette
//! and shortcut run.

use crate::app::App;
use crate::commands::{self, Command};
use crate::tools;
use rune::{El, Icon, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};
use rune_theme_opencode::icons as ic;

struct Group {
    name: &'static str,
    ids: &'static [&'static str],
}

struct Tab {
    name: &'static str,
    groups: &'static [Group],
}

/// WPS-like tabs, in WPS's order, with no repeated commands. Each command lives under the
/// category it belongs to: content creation under 插入, page organisation under 页面, markup
/// under 批注, signing and stamping together under 保护, and scan OCR under 扫描件.
const TABS: &[Tab] = &[
    Tab { name: "开始", groups: &[
        Group { name: "编辑文字", ids: &["edit-text", "text-box", "copy-text-box", "edit-text-box"] },
        Group { name: "绘图", ids: &["draw", "remove-last-mark"] },
    ]},
    Tab { name: "插入", groups: &[
        Group { name: "插入对象", ids: &["image", "take-snapshot", "snapshot-copy"] },
        Group { name: "页眉页脚", ids: &["header-footer", "number", "bookmark", "place-text-box"] },
        Group { name: "水印与图章", ids: &["stamp"] },
    ]},
    Tab { name: "编辑", groups: &[
        Group { name: "内容修订", ids: &["crop", "redact", "flatten-forms-and-markup"] },
        Group { name: "清理与处理", ids: &["remove-watermarks", "remove-metadata", "convert-to-greyscale", "repair-accessibility"] },
    ]},
    Tab { name: "页面", groups: &[
        Group { name: "页面组织", ids: &["insert", "delete-selected", "extract", "split"] },
        Group { name: "页面重排", ids: &["interleave", "interleave-reversed", "deinterleave", "select-odd-pages", "select-even-pages", "reverse-pages"] },
        Group { name: "旋转与裁剪", ids: &["rotate-left", "rotate-right", "cover-page", "add-margins", "trim-margins"] },
        Group { name: "拼版", ids: &["make-booklet", "arrange-on-sheets"] },
        Group { name: "视图", ids: &["single-page", "two-pages", "page-grid", "split-view", "dark-pages", "right-to-left"] },
    ]},
    Tab { name: "批注", groups: &[
        Group { name: "添加批注", ids: &["note", "highlight", "underline", "strike-through"] },
        Group { name: "管理批注", ids: &["show-notes", "notes", "next-note", "previous-note", "show-annotation-counts"] },
    ]},
    Tab { name: "工具", groups: &[
        Group { name: "文档", ids: &["print", "properties", "check-accessibility", "outline-generate"] },
        Group { name: "检查", ids: &["show-size-breakdown", "show-fonts", "show-colour-spaces", "show-attachments", "show-page-boxes"] },
        Group { name: "导航", ids: &["back", "forward"] },
        Group { name: "修复", ids: &["save-repaired-copy"] },
    ]},
    Tab { name: "保护", groups: &[
        Group { name: "加密与权限", ids: &["encrypt", "restrict-permissions", "show-security"] },
        Group { name: "签名与印章", ids: &["sign", "sign-new", "stamps", "signatures", "cert-command"] },
    ]},
    Tab { name: "转换", groups: &[
        Group { name: "导出", ids: &["export-images", "export-embedded-images", "save-as-pdfa", "save-as-pdf"] },
        Group { name: "合并与优化", ids: &["merge-pdfs", "create-pdf-from-images", "reduce"] },
    ]},
    Tab { name: "扫描件", groups: &[
        Group { name: "扫描与识别", ids: &["scan", "recognize-page", "rescan-pages", "stop-scanning"] },
        Group { name: "点字编辑", ids: &["scan-edit"] },
    ]},
    #[cfg(feature = "office")]
    Tab { name: "文档", groups: &[
        Group { name: "Word 文档", ids: &["office-new-doc"] },
    ]},
    #[cfg(feature = "office")]
    Tab { name: "表格", groups: &[
        Group { name: "Excel 表格", ids: &["office-new-sheet"] },
    ]},
];

pub(crate) const RIBBON_H: f32 = 128.0;

/// Icons for commands whose entry in `commands.rs` has no tool icon, so every ribbon tile has one.
fn fallback_icon(id: &str) -> Option<&'static Icon> {
    Some(match id {
        "office-new-doc" => &ic::FILE_DOCUMENT,
        "office-new-sheet" => &ic::GRID_PLUS,
        "copy-text-box" => &ic::OUTLINE_COPY,
        "edit-text-box" => &ic::EDIT,
        "remove-last-mark" => &ic::OUTLINE_UNDO,
        "take-snapshot" => &tools::SNAPSHOT,
        "snapshot-copy" => &ic::COPY,
        "place-text-box" => &ic::PLUS,
        "flatten-forms-and-markup" => &tools::FLATTEN,
        "remove-watermarks" => &ic::OUTLINE_EYE_SLASH,
        "remove-metadata" => &ic::OUTLINE_TRASH,
        "convert-to-greyscale" => &ic::APPEARANCE,
        "repair-accessibility" => &tools::ACCESSIBILITY,
        "arrange-on-sheets" => &ic::GRID_PLUS,
        "delete-selected" => &ic::OUTLINE_TRASH,
        "make-booklet" => &ic::FILE_DOCUMENT,
        "interleave" | "interleave-reversed" => &tools::INTERLEAVE,
        "deinterleave" => &tools::DEINTERLEAVE,
        "select-odd-pages" | "select-even-pages" => &ic::CHECKLIST,
        "reverse-pages" => &tools::REVERSE,
        "add-margins" => &ic::EXPAND,
        "trim-margins" => &ic::COLLAPSE,
        "dark-pages" => &ic::APPEARANCE,
        "show-notes" => &ic::COMMENT,
        "notes" => &ic::OUTLINE_BROWSER_ANNOTATE,
        "next-note" => &ic::ARROW_RIGHT,
        "previous-note" => &ic::ARROW_LEFT,
        "show-annotation-counts" => &ic::BULLET_LIST,
        "show-size-breakdown" => &ic::WINDOW_ANALYTICS,
        "show-fonts" => &ic::OUTLINE_TEXT,
        "show-colour-spaces" => &ic::SLIDERS,
        "show-attachments" => &tools::PAPERCLIP,
        "show-page-boxes" => &ic::CUBE,
        "save-repaired-copy" => &ic::DOWNLOAD,
        "restrict-permissions" => &tools::LOCK_OPEN,
        "show-security" => &ic::SHIELD,
        "signatures" => &ic::CHECK,
        "sign-new" => &ic::PLUS,
        "cert-command" => &ic::CIRCLE_CHECK,
        "export-embedded-images" => &ic::OUTLINE_PHOTO,
        "save-as-pdfa" => &ic::FILE_DOCUMENT,
        "save-as-pdf" => &ic::DOWNLOAD,
        "merge-pdfs" => &ic::BRANCH_OUT,
        "create-pdf-from-images" => &ic::PHOTO,
        "recognize-page" => &ic::MAGNIFYING_GLASS,
        "rescan-pages" => &ic::REFRESH,
        "stop-scanning" => &ic::STOP,
        "scan-edit" => &ic::EDIT,
        _ => return None,
    })
}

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
    let glyph = c.tool.map(|(_, g)| g).or_else(|| fallback_icon(id));
    let mut b = Button::new(name.clone())
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .help(name.clone())
        .shortcut(keys)
        .on_press(move |s: &mut App, tx: &mut Tx| c.run(s, tx));
    if let Some(glyph) = glyph {
        // Button's root is a row of fixed height; give it a stacked icon-over-label body and
        // enlarge the row to hold both, keeping the kit's hover/press/focus skins.
        let label = name.clone();
        b = b.label_with(move |font, ink| {
            col().gap(2.0).center()
                .child(icon(glyph, 20.0).color(ink))
                .child(text(label.clone()).font(font).color(ink))
        });
    }
    let e = b.build(k).key(format!("ribbon-{id}")).preserve_focus_on_press(true);
    let e = if glyph.is_some() { e.h(48.0).px(5.0) } else { e };
    // Signatures and stamps keep their library ▾ beside the main button (as in upstream's
    // toolbar): the popovers anchor to these triggers, so a saved signature can be chosen,
    // replaced or deleted and a stamp library can actually be opened.
    Some(match id {
        "sign" => col().key("ribbon-sign-pill").center().gap(0.0)
            .child(e).child(crate::edit::sign::arrow(s, k, false)),
        "stamps" => col().key("ribbon-stamps-pill").center().gap(0.0)
            .child(e).child(crate::edit::stamping::arrow(s, k, false)),
        // Highlight's and Draw's style ▾ (mark/drawing kind, colour, and shape fill) comes from
        // the command table's own options menu, so their full upstream styling stays reachable.
        "highlight" | "draw" => {
            let static_id: &'static str = if id == "highlight" { "highlight" } else { "draw" };
            col().key(format!("ribbon-{id}-pill")).center().gap(0.0)
                .child(e).child(crate::tools::options(s, k, static_id, false).build(k, &mut Vec::new()))
        }
        _ => e,
    })
}

fn rule(k: &Kit, key: &str) -> El {
    el().key(key).w(1.0).h(56.0).mx(10.0).radius(0.5).fill(k.c.border_muted)
}

fn group(s: &App, k: &Kit, g: &Group, gi: usize) -> Option<El> {
    let buttons: Vec<El> = g.ids.iter().filter_map(|id| button(s, k, id)).collect();
    if buttons.is_empty() { return None; }
    Some(
        col().key(format!("ribbon-group-{gi}")).gap(2.0)
            .child(text(g.name).font(k.ty.small).color(k.c.text_muted).px(2.0))
            .child(row().gap(2.0).center_y().flex_wrap().children(buttons)),
    )
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ribbon_has_no_duplicate_commands_and_every_tile_has_an_icon() {
        let mut seen = HashSet::new();
        for tab in TABS {
            for g in tab.groups {
                for id in g.ids {
                    assert!(seen.insert(*id), "duplicate ribbon command: {id}");
                    let c = command(id).unwrap_or_else(|| panic!("unknown ribbon command: {id}"));
                    assert!(c.tool.is_some() || fallback_icon(id).is_some(), "missing icon for {id}");
                }
            }
        }
    }
}

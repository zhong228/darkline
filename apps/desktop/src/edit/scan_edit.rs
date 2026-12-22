//! Click-to-edit on a scanned (image-only) page: click a word with the Edit text tool, it is
//! outlined in place and a floating toolbar offers the replacement text, font family and size.
//! Applying erases only that word's image pixels and draws the replacement in its box. One word
//! at a time — never a document-wide find-and-replace. The Op chain is the same one the CLI's
//! `scan-edit` runs, and the floating bar uses the same Popover pattern as the note bubble.

use crate::app::App;
use reader_i18n::t;
use reader_ops::edit::{self, Op, OpResult};
use rune::{self, Color, El, TextEdit, Tx, col, el, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Kit, Placement, Popover, TextInput};

/// The single word picked on the page, in page space.
#[derive(Clone)]
pub struct Picked {
    pub page: usize,
    pub rect: [f64; 4],
    pub word: String,
}

#[derive(Default)]
pub struct State {
    /// The word currently outlined on the page, with its floating toolbar.
    pub picked: Option<Picked>,
    /// The replacement text typed in the floating toolbar.
    pub text: TextEdit,
    /// The font family (a system family such as 宋体 / SimSun / Microsoft YaHei).
    pub font: TextEdit,
    /// The font size in points; blank means the picked word's height.
    pub size: TextEdit,
    /// The find-and-replace dialog (Ribbon ▸ Replace scanned text), kept as a fallback entry.
    pub open: bool,
    dialog_page: usize,
    dialog_tab: u64,
    find: TextEdit,
    replace: TextEdit,
    note: Option<String>,
}

/// The word under a page point, recognising the page first when needed.
pub fn hit_word(s: &mut App, page: usize, pt: [f64; 2]) -> Option<Picked> {
    let doc = s.tab()?.doc.clone()?;
    let rec = s.ocr.recognizer();
    rec.recognize(&doc, page, &reader_core::CancelToken::new());
    let tp = doc.text_page(page).ok()?;
    let p = reader_core::Point::new(pt[0] as f32, pt[1] as f32);
    let i = tp.char_at(p).or_else(|| tp.char_near(p))?;
    let w = tp.word_of(i)?;
    let word = tp.text_range(w.chars.clone()).trim().to_string();
    if word.is_empty() { return None; }
    let r = w.bbox;
    Some(Picked { page, rect: [r.x0 as f64, r.y0 as f64, r.x1 as f64, r.y1 as f64], word })
}

/// Pick the word at `pt` on `page` for in-place editing. True when one was found.
pub fn open_at(s: &mut App, page: usize, pt: [f64; 2]) -> bool {
    let Some(p) = hit_word(s, page, pt) else { return false };
    let mut text = TextEdit::default();
    text.text = p.word.clone();
    let mut font = TextEdit::default();
    font.text = "Microsoft YaHei".into();
    s.edit.scan_edit.picked = Some(p);
    s.edit.scan_edit.text = text;
    s.edit.scan_edit.font = font;
    s.edit.scan_edit.size = TextEdit::default();
    s.edit.scan_edit.note = None;
    true
}

/// Open the find-and-replace dialog from the Ribbon button.
pub fn open(s: &mut App) {
    let Some(tab) = s.tab() else { return };
    let id = tab.id;
    let page = tab.view.vis.current;
    let mut font = TextEdit::default();
    font.text = "Microsoft YaHei".into();
    s.edit.scan_edit = State { open: true, dialog_page: page, dialog_tab: id, font, ..Default::default() };
}

/// Outline the picked word on page `i` and place the anchor for the floating toolbar.
pub fn overlay(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    let Some(p) = s.edit.scan_edit.picked.as_ref().filter(|p| p.page == i) else { return e };
    let [x0, y0, x1, y1] = p.rect.map(|v| v as f32 * z);
    let w = (x1 - x0 + 4.0).max(12.0);
    let h = (y1 - y0 + 4.0).max(12.0);
    e = e.child(
        el().key("scan-edit-trigger")
            .absolute(x0 - 2.0, y0 - 2.0).size(w, h).radius(2.0)
            .fill(Color { a: 0.10, ..k.c.border_focus })
            .border(1.5, k.c.border_focus),
    );
    e
}

/// The floating toolbar over the picked word: replacement text, font family, size, Apply/Cancel.
pub fn floating(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if s.edit.scan_edit.picked.is_none() {
        return;
    }
    let st = &s.edit.scan_edit;
    let text = TextInput::new(&st.text).label(t::scan_edit_replace().to_string()).width(Some(180.0)).autofocus()
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.text).build(k).key("scan-float-text");
    let font = TextInput::new(&st.font).label(t::scan_edit_font().to_string()).width(Some(150.0))
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.font).build(k).key("scan-float-font");
    let size = TextInput::new(&st.size).label(t::scan_edit_size().to_string()).width(Some(70.0))
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.size).build(k).key("scan-float-size");
    let actions = row().w_full().gap(6.0).justify_end()
        .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
            .on_press(|s: &mut App| s.edit.scan_edit.picked = None).build(k).key("scan-float-cancel"))
        .child(Button::new(t::scan_edit_apply()).variant(ButtonVariant::Submit).control_size(ControlSize::Small)
            .on_press(|s: &mut App, _tx: &mut Tx| apply_picked(s)).build(k).key("scan-float-apply"));
    let body = col().key("scan-float-body").gap(8.0).w(260.0)
        .child(text).child(row().gap(6.0).child(font).child(size)).child(actions);
    // The anchor key in overlay() is "scan-edit-trigger", which pairs with "{key}-trigger".
    let _ = Popover::new("scan-edit")
        .label(t::scan_edit_title())
        .trigger(el())
        .open(true)
        .placement(Placement::BottomStart)
        .on_close(|s: &mut App| s.edit.scan_edit.picked = None)
        .padding(12.0)
        .child(body)
        .build(k, layer);
}

/// Erase only the picked word's image pixels and write the replacement in its box.
fn apply_picked(s: &mut App) {
    let Some(p) = s.edit.scan_edit.picked.clone() else { return };
    let text = s.edit.scan_edit.text.text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let Some(ed) = super::editor(s) else { return };
    let areas = vec![(p.page, vec![p.rect])];
    let images = match edit::redact::images_under(&ed.doc, &areas) {
        Ok(i) => i,
        Err(e) => { reader_log::error!("scan edit: images under word: {e}"); return; }
    };
    let Some(OpResult::Redacted(_)) = super::apply(s, Op::Redact {
        areas: areas.clone(), images, fill: Some([1.0, 1.0, 1.0]),
        terms: vec![p.word.clone()], remove_hidden: false,
    }) else { return };
    let family = s.edit.scan_edit.font.text.trim();
    let font = if family.is_empty() { edit::FontSpec::Standard(edit::StandardFont::Helvetica) } else { edit::FontSpec::System(family.to_string()) };
    let size = match s.edit.scan_edit.size.text.trim().parse::<f64>() {
        Ok(v) if v > 0.0 => v,
        _ => (p.rect[3] - p.rect[1]).max(1.0),
    };
    let item = edit::fonts::TextBox {
        text, rect: p.rect, font, size, line_height: 1.0, color: [0.0, 0.0, 0.0],
        opacity: 1.0, align: edit::Align::Left, rotate_deg: 0.0, under: false,
        ocg: None, invisible: false, letter_spacing: 0.0,
    };
    if super::apply(s, Op::AddText { page: p.page, item }).is_some() {
        s.edit.scan_edit.picked = None;
    }
}

/// The find-and-replace dialog (Ribbon fallback entry).
pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.edit.scan_edit.open { return; }
    let st = &s.edit.scan_edit;
    let find = TextInput::new(&st.find).label(t::scan_edit_find().to_string()).width(None).autofocus()
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.find).build(k).key("scan-edit-find");
    let replace = TextInput::new(&st.replace).label(t::scan_edit_replace().to_string()).width(None)
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.replace).build(k).key("scan-edit-replace");
    let font = TextInput::new(&st.font).label(t::scan_edit_font().to_string()).width(None)
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.font).build(k).key("scan-edit-font");
    let size = TextInput::new(&st.size).label(t::scan_edit_size().to_string()).width(None)
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.size).build(k).key("scan-edit-size");
    let actions = row().w_full().padding(16.0).gap(8.0).justify_end()
        .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.edit.scan_edit.open = false).build(k).key("scan-edit-cancel"))
        .child(Button::new(t::scan_edit_apply()).variant(ButtonVariant::Submit).on_press(|s: &mut App, _tx: &mut Tx| apply_dialog(s)).build(k).key("scan-edit-apply"));
    let mut d = Dialog::new("scan-edit", t::scan_edit_title()).close_button(false)
        .description(t::scan_edit_about()).width(460.0).fit().open(true)
        .on_close(|s: &mut App| s.edit.scan_edit.open = false);
    d = d.child(col().key("scan-edit-fields").w_full().padding(16.0).gap(10.0).child(find).child(replace).child(font).child(size));
    if let Some(note) = &st.note {
        d = d.child(row().w_full().padding(16.0).child(crate::chrome::inline_error("scan-edit-note", note.clone(), k).grow(1.0)));
    }
    d.child(actions).build(k, layer);
}

fn apply_dialog(s: &mut App) {
    let find = s.edit.scan_edit.find.text.trim().to_string();
    let replace = s.edit.scan_edit.replace.text.clone();
    if find.is_empty() { s.edit.scan_edit.note = Some(t::scan_edit_empty_find().to_string()); return; }
    let (page, tab_id) = (s.edit.scan_edit.dialog_page, s.edit.scan_edit.dialog_tab);
    if s.tab().map_or(true, |t| t.id != tab_id) { s.edit.scan_edit.open = false; return; }
    let Some(doc) = s.tab().and_then(|t| t.doc.clone()) else { return };
    s.ocr.recognizer().recognize(&doc, page, &reader_core::CancelToken::new());
    let Ok(tp) = doc.text_page(page) else { return };
    let hits = tp.find(&find, reader_core::SearchOptions::default());
    if hits.is_empty() { s.edit.scan_edit.note = Some(t::scan_edit_not_found(&find).to_string()); return; }
    let mut rects: Vec<[f64; 4]> = Vec::new();
    for h in &hits {
        for r in tp.range_rects(h.start..h.end) {
            rects.push([r.x0 as f64 - 0.5, r.y0 as f64 - 0.5, r.x1 as f64 + 0.5, r.y1 as f64 + 0.5]);
        }
    }
    let areas = vec![(page, rects.clone())];
    let Some(ed) = super::editor(s) else { return };
    let Ok(images) = edit::redact::images_under(&ed.doc, &areas) else { return };
    if super::apply(s, Op::Redact { areas, images, fill: Some([1.0, 1.0, 1.0]), terms: vec![find], remove_hidden: false }).is_none() { return; }
    let family = s.edit.scan_edit.font.text.trim();
    let font = if family.is_empty() { edit::FontSpec::Standard(edit::StandardFont::Helvetica) } else { edit::FontSpec::System(family.to_string()) };
    let size = match s.edit.scan_edit.size.text.trim().parse::<f64>() {
        Ok(v) if v > 0.0 => v,
        _ => rects.iter().map(|r| (r[3] - r[1]).max(1.0)).fold(f64::INFINITY, f64::min),
    };
    for r in &rects {
        let item = edit::fonts::TextBox { text: replace.clone(), rect: *r, font: font.clone(), size,
            line_height: 1.0, color: [0.0, 0.0, 0.0], opacity: 1.0, align: edit::Align::Left,
            rotate_deg: 0.0, under: false, ocg: None, invisible: false, letter_spacing: 0.0 };
        if super::apply(s, Op::AddText { page, item }).is_none() { return; }
    }
    s.edit.scan_edit.open = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picked word outlines its box and mounts the floating toolbar whose anchor key pairs with
    /// the Popover's default "{key}-trigger" (i.e. Popover "scan-edit" ↔ "scan-edit-trigger").
    #[test]
    fn floating_toolbar_mounts_for_a_picked_word() {
        let mut app = crate::app::init_headless();
        let k = crate::chrome::kit(false);
        let mut layer = Vec::new();
        floating(&app, &k, &mut layer);
        assert!(layer.is_empty(), "no picked word means no toolbar");
        app.edit.scan_edit.picked = Some(Picked { page: 0, rect: [10.0, 20.0, 60.0, 40.0], word: "HELLO".into() });
        let e = overlay(&app, 0, 1.0, &k, el());
        let _ = e; // the anchor element is keyed "scan-edit-trigger" for Popover "scan-edit"
        floating(&app, &k, &mut layer);
        assert!(!layer.is_empty(), "a picked word must mount the floating toolbar");
    }
}

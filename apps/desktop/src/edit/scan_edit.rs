//! Click-to-edit on a scanned (image-only) page, following WPS PDF's interaction: OCR the page,
//! click a word to outline it in place, and show a floating toolbar with the replacement text,
//! font family, size, bold and colour. Applying erases only that word's image pixels and draws the
//! replacement in its box. One word at a time — never a document-wide find-and-replace. The Op
//! chain is the same one the CLI's `scan-edit` runs.

use crate::app::App;
use reader_i18n::t;
use reader_ops::edit::{self, Op, OpResult};
use rune::{self, Color, El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Kit, Placement, Popover, TextInput};

/// Common Chinese document fonts, shown by their familiar names and mapped to system families.
const FONTS: &[(&str, &str)] = &[
    ("宋体", "SimSun"),
    ("黑体", "SimHei"),
    ("微软雅黑", "Microsoft YaHei"),
    ("楷体", "KaiTi"),
    ("仿宋", "FangSong"),
];
const COLOURS: &[(&str, [f64; 3])] = &[
    ("黑", [0.0, 0.0, 0.0]),
    ("红", [0.80, 0.12, 0.12]),
    ("蓝", [0.12, 0.25, 0.70]),
];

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
    /// Replacement text typed in the floating toolbar.
    pub text: TextEdit,
    /// Font size in points.
    pub size: TextEdit,
    /// Selected font index into FONTS.
    pub font: usize,
    /// Bold toggle.
    pub bold: bool,
    /// Selected colour index into COLOURS.
    pub colour: usize,
    /// The find-and-replace dialog (Ribbon ▸ Replace scanned text), kept as a fallback entry.
    pub open: bool,
    dialog_page: usize,
    dialog_tab: u64,
    find: TextEdit,
    replace: TextEdit,
    note: Option<String>,
}

/// Convert the OCR box height to a matching point size. OCR boxes include leading and padding,
/// so the printed glyphs are roughly three quarters of the box height.
fn fit_size(rect: [f64; 4]) -> f64 {
    ((rect[3] - rect[1]) * 0.72).round().clamp(6.0, 72.0)
}

/// The word under a page-space point, recognising the page first when needed. Only accepts a
/// point actually on a recognised character (within a small 8 pt tolerance), so clicking outside
/// the page or in blank margins never picks a word.
pub fn hit_word(s: &mut App, page: usize, pt: [f64; 2]) -> Option<Picked> {
    let doc = s.tab()?.doc.clone()?;
    let rec = s.ocr.recognizer();
    rec.recognize(&doc, page, &reader_core::CancelToken::new());
    let tp = doc.text_page(page).ok()?;
    let p = reader_core::Point::new(pt[0] as f32, pt[1] as f32);
    let i = tp.char_at(p).or_else(|| {
        let j = tp.char_near(p)?;
        let r = tp.chars.get(j)?.quad.bbox();
        let dx = if p.x < r.x0 { r.x0 - p.x } else if p.x > r.x1 { p.x - r.x1 } else { 0.0 };
        let dy = if p.y < r.y0 { r.y0 - p.y } else if p.y > r.y1 { p.y - r.y1 } else { 0.0 };
        ((dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() <= 8.0)
            .then_some(j)
    })?;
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
    let mut size = TextEdit::default();
    size.text = format!("{:.0}", fit_size(p.rect));
    let st = &mut s.edit.scan_edit;
    st.picked = Some(p);
    st.text = text;
    st.size = size;
    st.bold = false;
    st.colour = 0;
    true
}

/// Cancel the current pick (called by the Cancel button or a click on blank page space).
pub fn cancel(s: &mut App) {
    s.edit.scan_edit.picked = None;
}

/// Open the find-and-replace dialog from the Ribbon button.
pub fn open(s: &mut App) {
    let Some(tab) = s.tab() else { return };
    let id = tab.id;
    let page = tab.view.vis.current;
    let mut size = TextEdit::default();
    size.text = "12".into();
    s.edit.scan_edit = State { open: true, dialog_page: page, dialog_tab: id, size, ..Default::default() };
}

/// Outline the picked word on page `i` and place the anchor for the floating toolbar.
pub fn overlay(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    let Some(p) = s.edit.scan_edit.picked.as_ref().filter(|p| p.page == i) else { return e };
    let [x0, y0, x1, y1] = p.rect.map(|v| v as f32 * z);
    let w = (x1 - x0 + 4.0).max(12.0);
    let h = (y1 - y0 + 4.0).max(12.0);
    // Anchor key "scan-edit-trigger" pairs with Popover "scan-edit" (default "{key}-trigger").
    e = e.child(
        el().key("scan-edit-trigger")
            .absolute(x0 - 2.0, y0 - 2.0).size(w, h).radius(2.0)
            .fill(Color { a: 0.12, ..k.c.border_focus })
            .border(1.5, k.c.border_focus),
    );
    e
}

/// WPS-style floating toolbar over the picked word: labelled controls for text, font, size,
/// bold and colour, plus Cancel / Apply. No silent dismissal on outside clicks: a click on
/// another word calls `open_at` and moves the bar, a click on blank space calls `cancel`.
pub fn floating(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let st = &s.edit.scan_edit;
    let Some(p) = st.picked.as_ref() else { return };
    let _ = p;
    let text = TextInput::new(&st.text).width(Some(140.0)).autofocus()
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.text).build(k).key("scan-float-text");
    let size = TextInput::new(&st.size).width(Some(56.0))
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.size).build(k).key("scan-float-size");
    let bump = |delta: f64| move |s: &mut App| {
        let v = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or(12.0);
        s.edit.scan_edit.size.text = format!("{:.0}", (v + delta).clamp(6.0, 72.0));
    };
    let size_row = row().gap(2.0).center_y()
        .child(size)
        .child(Button::new("A-").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small).on_press(bump(-1.0)).build(k).key("scan-size-down"))
        .child(Button::new("A+").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small).on_press(bump(1.0)).build(k).key("scan-size-up"));
    let fonts = row().gap(3.0).center_y().flex_wrap().children(FONTS.iter().enumerate().map(|(i, (label, _))| {
        Button::new(*label)
            .variant(if i == st.font { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut App| s.edit.scan_edit.font = i)
            .build(k).key(format!("scan-font-{i}"))
    }));
    let colours = row().gap(3.0).center_y().children(COLOURS.iter().enumerate().map(|(i, (label, rgb))| {
        let c = *rgb;
        let swatch = el().key(format!("scan-colour-dot-{i}")).size(13.0, 13.0).radius(7.0)
            .fill(Color { r: c[0] as f32, g: c[1] as f32, b: c[2] as f32, a: 1.0 });
        Button::new(*label).variant(if i == st.colour { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut App| s.edit.scan_edit.colour = i)
            .build(k).key(format!("scan-colour-{i}")).child(swatch)
    }));
    let bold = Button::new("B").variant(if st.bold { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
        .control_size(ControlSize::Small).help("加粗")
        .on_press(|s: &mut App| s.edit.scan_edit.bold = !s.edit.scan_edit.bold)
        .build(k).key("scan-bold");
    let field = |label: &'static str, e: El, key: &str| {
        col().key(format!("{key}-col")).gap(3.0)
            .child(rune::text(label).font(k.ty.small).color(k.c.text_muted).px(2.0))
            .child(e)
    };
    let actions = row().w_full().gap(8.0).justify_end().mt(2.0)
        .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
            .on_press(cancel).build(k).key("scan-float-cancel"))
        .child(Button::new(t::scan_edit_apply()).variant(ButtonVariant::Submit).control_size(ControlSize::Small)
            .on_press(|s: &mut App, _tx: &mut Tx| apply_picked(s)).build(k).key("scan-float-apply"));
    let body = col().key("scan-float-body").gap(8.0).w(320.0)
        .child(field("替换文字", text, "scan-text"))
        .child(field("字号", size_row, "scan-size"))
        .child(field("字体", fonts, "scan-font"))
        .child(row().gap(8.0).center_y()
            .child(field("加粗", bold, "scan-bold"))
            .child(field("颜色", colours, "scan-colour")))
        .child(actions);
    let _ = Popover::new("scan-edit")
        .label(t::scan_edit_title())
        .trigger(el())
        .open(true)
        .placement(Placement::BottomStart)
        .padding(12.0)
        .child(body)
        .build(k, layer);
}

/// Font family matching the chosen font and bold state.
fn chosen_font(i: usize, bold: bool) -> edit::FontSpec {
    let name = if bold && i == 0 { "SimHei" } else { FONTS.get(i).map(|f| f.1).unwrap_or("SimSun") };
    edit::FontSpec::System(name.to_string())
}

/// Erase only the picked word's image pixels and write the replacement in its box.
fn apply_picked(s: &mut App) {
    let Some(p) = s.edit.scan_edit.picked.clone() else { return };
    let text = s.edit.scan_edit.text.text.trim().to_string();
    if text.is_empty() { return; }
    let Some(ed) = super::editor(s) else { return };
    // Slightly pad the erase box so no stroke of the old glyph survives at the edges.
    let r = [p.rect[0] - 0.5, p.rect[1] - 0.5, p.rect[2] + 0.5, p.rect[3] + 0.5];
    let areas = vec![(p.page, vec![r])];
    let images = match edit::redact::images_under(&ed.doc, &areas) {
        Ok(i) => i,
        Err(e) => { reader_log::error!("scan edit: images under word: {e}"); return; }
    };
    let Some(OpResult::Redacted(_)) = super::apply(s, Op::Redact {
        areas, images, fill: Some([1.0, 1.0, 1.0]), terms: vec![p.word.clone()], remove_hidden: false,
    }) else { return };
    let font = chosen_font(s.edit.scan_edit.font, s.edit.scan_edit.bold);
    let size = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or_else(|_| fit_size(p.rect)).clamp(6.0, 72.0);
    let color = COLOURS.get(s.edit.scan_edit.colour).map(|c| c.1).unwrap_or([0.0, 0.0, 0.0]);
    let ink = [p.rect[0], p.rect[1], p.rect[2], p.rect[3]];
    let item = edit::fonts::TextBox {
        text, rect: ink, font, size, line_height: 1.0, color, opacity: 1.0, align: edit::Align::Left,
        rotate_deg: 0.0, under: false, ocg: None, invisible: false, letter_spacing: 0.0,
    };
    if super::apply(s, Op::AddText { page: p.page, item }).is_some() {
        cancel(s);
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
    let size = TextInput::new(&st.size).label(t::scan_edit_size().to_string()).width(None)
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.size).build(k).key("scan-edit-size");
    let fonts = row().gap(3.0).center_y().flex_wrap().children(FONTS.iter().enumerate().map(|(i, (label, _))| {
        Button::new(*label).variant(if i == st.font { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut App| s.edit.scan_edit.font = i)
            .build(k).key(format!("scan-dlg-font-{i}"))
    }));
    let actions = row().w_full().padding(16.0).gap(8.0).justify_end()
        .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.edit.scan_edit.open = false).build(k).key("scan-edit-cancel"))
        .child(Button::new(t::scan_edit_apply()).variant(ButtonVariant::Submit).on_press(|s: &mut App, _tx: &mut Tx| apply_dialog(s)).build(k).key("scan-edit-apply"));
    let mut d = Dialog::new("scan-edit-dialog", t::scan_edit_title()).close_button(false)
        .description(t::scan_edit_about()).width(460.0).fit().open(true)
        .on_close(|s: &mut App| s.edit.scan_edit.open = false);
    d = d.child(col().key("scan-edit-fields").w_full().padding(16.0).gap(10.0)
        .child(find).child(replace).child(size)
        .child(col().gap(3.0).child(rune::text("字体").font(k.ty.small).color(k.c.text_muted)).child(fonts)));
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
    let font = chosen_font(s.edit.scan_edit.font, s.edit.scan_edit.bold);
    let size = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or_else(|_| fit_size(rects[0])).clamp(6.0, 72.0);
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

    #[test]
    fn floating_toolbar_mounts_for_a_picked_word() {
        let mut app = crate::app::init_headless();
        let k = crate::chrome::kit(false);
        let mut layer = Vec::new();
        floating(&app, &k, &mut layer);
        assert!(layer.is_empty(), "no picked word means no toolbar");
        app.edit.scan_edit.picked = Some(Picked { page: 0, rect: [10.0, 20.0, 60.0, 40.0], word: "HELLO".into() });
        let _ = overlay(&app, 0, 1.0, &k, el());
        floating(&app, &k, &mut layer);
        assert!(!layer.is_empty(), "a picked word must mount the floating toolbar");
    }

    #[test]
    fn ocr_box_height_maps_to_matching_point_size() {
        assert_eq!(fit_size([0.0, 0.0, 20.0, 20.0]), 14.0);
        assert_eq!(fit_size([0.0, 0.0, 30.0, 30.0]), 22.0);
    }

    #[test]
    fn font_choices_map_to_system_families() {
        assert_eq!(chosen_font(0, false), edit::FontSpec::System("SimSun".into()));
        assert_eq!(chosen_font(0, true), edit::FontSpec::System("SimHei".into()));
        assert_eq!(chosen_font(2, false), edit::FontSpec::System("Microsoft YaHei".into()));
        assert_eq!(FONTS.len(), 5);
        assert_eq!(COLOURS.len(), 3);
    }
}

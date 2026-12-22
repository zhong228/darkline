//! Replace text on a scanned (image-only) page from the UI: recognise the page, find the words,
//! paint over the image pixels under them, then draw the replacement in place. This is the scan
//! counterpart of `edit-text` (which rewrites the content stream's own glyphs and can't touch a
//! page that is only a picture). The Op chain is the same one the CLI's `scan-edit` runs, so the
//! desktop action and the command line produce the same result.

use crate::app::App;
use reader_i18n::t;
use reader_core::SearchOptions;
use reader_ops::edit::{self, Op, OpResult};
use rune::{self, El, Tx, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, TextInput};

#[derive(Default)]
pub struct State {
    /// The question is open.
    pub open: bool,
    /// The page the question was opened on (0-based).
    page: usize,
    /// The tab the question belongs to.
    tab: u64,
    /// Text to find and to write.
    pub find: TextEdit,
    pub replace: TextEdit,
    /// The font family for the replacement (a system family such as 宋体 / SimSun / Microsoft YaHei).
    pub font: TextEdit,
    /// Font size in points; empty means "match the found text".
    pub size: TextEdit,
    /// A message to show in the dialog (error or result).
    note: Option<String>,
}

/// Open the question for the page in view.
pub fn open(s: &mut App) {
    let Some(tab) = s.tab() else { return };
    let page = tab.view.vis.current;
    let id = tab.id;
    let mut font = TextEdit::default();
    font.text = "Microsoft YaHei".into();
    s.edit.scan_edit = State { open: true, page, tab: id, font, ..Default::default() };
}

/// The word under a page point, recognising the page first when needed. Returns its text and
/// rectangle so a click on a scan can prefill the replace question with exactly that word.
pub fn hit_word(s: &mut App, page: usize, pt: [f64; 2]) -> Option<(String, [f64; 4])> {
    let doc = s.tab()?.doc.clone()?;
    // Recognise synchronously so the words are in the text layer even on the first click.
    let rec = s.ocr.recognizer();
    rec.recognize(&doc, page, &reader_core::CancelToken::new());
    let tp = doc.text_page(page).ok()?;
    let i = tp.char_at(reader_core::Point::new(pt[0] as f32, pt[1] as f32))
        .or_else(|| tp.char_near(reader_core::Point::new(pt[0] as f32, pt[1] as f32)))?;
    let w = tp.word_of(i)?;
    let text = tp.text_range(w.chars.clone()).trim().to_string();
    if text.is_empty() { return None; }
    let r = w.bbox;
    Some((text, [r.x0 as f64, r.y0 as f64, r.x1 as f64, r.y1 as f64]))
}

/// Open the question with a clicked word already in the Find field (WPS-like: click the word,
/// then change it). `page`/`pt` are page space.
pub fn open_at(s: &mut App, page: usize, pt: [f64; 2]) -> bool {
    let Some((word, _rect)) = hit_word(s, page, pt) else { return false };
    let id = s.tab().map_or(0, |t| t.id);
    let mut find = TextEdit::default();
    find.text = word;
    let mut font = TextEdit::default();
    font.text = "Microsoft YaHei".into();
    s.edit.scan_edit = State { open: true, page, tab: id, find, font, ..Default::default() };
    true
}

/// The find/replace question, drawn as a dialog over the window.
pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.edit.scan_edit.open {
        return;
    }
    let st = &s.edit.scan_edit;
    let find = TextInput::new(&st.find)
        .label(t::scan_edit_find().to_string())
        .width(None)
        .autofocus()
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.find)
        .build(k)
        .key("scan-edit-find");
    let replace = TextInput::new(&st.replace)
        .label(t::scan_edit_replace().to_string())
        .width(None)
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.replace)
        .build(k)
        .key("scan-edit-replace");
    let font = TextInput::new(&st.font)
        .label(t::scan_edit_font().to_string())
        .width(None)
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.font)
        .build(k)
        .key("scan-edit-font");
    let size = TextInput::new(&st.size)
        .label(t::scan_edit_size().to_string())
        .width(None)
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.size)
        .build(k)
        .key("scan-edit-size");
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.edit.scan_edit.open = false).build(k).key("scan-edit-cancel"))
        .child(Button::new(t::scan_edit_apply()).variant(ButtonVariant::Submit).on_press(|s: &mut App, _tx: &mut Tx| apply(s)).build(k).key("scan-edit-apply"));
    let mut d = Dialog::new("scan-edit", t::scan_edit_title())
        .close_button(false)
        .description(t::scan_edit_about())
        .width(460.0)
        .fit()
        .open(true)
        .on_close(|s: &mut App| s.edit.scan_edit.open = false);
    d = d.child(col().key("scan-edit-fields").w_full().padding(16.0).gap(10.0).child(find).child(replace).child(font).child(size));
    if let Some(note) = &st.note {
        d = d.child(row().w_full().padding(16.0).child(crate::chrome::inline_error("scan-edit-note", note.clone(), k).grow(1.0)));
    }
    d.child(actions).build(k, layer);
}

/// Recognise the page, find every occurrence, erase the image pixels under them, and write the
/// replacement at the same place. Errors are shown in the dialog; the editor's normal autosave
/// (or File ▸ Save) writes the file, as for every other edit.
fn apply(s: &mut App) {
    let find = s.edit.scan_edit.find.text.trim().to_string();
    let replace = s.edit.scan_edit.replace.text.clone();
    if find.is_empty() {
        s.edit.scan_edit.note = Some(t::scan_edit_empty_find().to_string());
        return;
    }
    let (page, tab_id) = (s.edit.scan_edit.page, s.edit.scan_edit.tab);
    if s.tab().map_or(true, |t| t.id != tab_id) {
        s.edit.scan_edit.open = false;
        return;
    }
    let Some(doc) = s.tab().and_then(|t| t.doc.clone()) else { return };
    // Recognise synchronously so the words exist in the text layer even on the first ask. Same
    // engine/cache the background workers use; on macOS Vision, on Windows/Linux PP-OCR.
    let rec = s.ocr.recognizer();
    let cancel = reader_core::CancelToken::new();
    rec.recognize(&doc, page, &cancel);
    let Ok(tp) = doc.text_page(page) else {
        s.edit.scan_edit.note = Some(t::scan_edit_not_applied().to_string());
        return;
    };
    let hits = tp.find(&find, SearchOptions::default());
    if hits.is_empty() {
        s.edit.scan_edit.note = Some(t::scan_edit_not_found(&find).to_string());
        return;
    }
    let mut rects: Vec<[f64; 4]> = Vec::new();
    for h in &hits {
        for r in tp.range_rects(h.start..h.end) {
            rects.push([r.x0 as f64 - 0.5, r.y0 as f64 - 0.5, r.x1 as f64 + 0.5, r.y1 as f64 + 0.5]);
        }
    }
    let areas: Vec<(usize, Vec<[f64; 4]>)> = vec![(page, rects.clone())];
    let Some(ed) = super::editor(s) else { return };
    let images = match edit::redact::images_under(&ed.doc, &areas) {
        Ok(i) => i,
        Err(e) => {
            reader_log::error!("scan edit: images under words: {e}");
            s.edit.scan_edit.note = Some(t::scan_edit_not_applied_because(e).to_string());
            return;
        }
    };
    let terms: Vec<String> = vec![find.clone()];
    let Some(OpResult::Redacted(_)) = super::apply(s, Op::Redact { areas: areas.clone(), images, fill: Some([1.0, 1.0, 1.0]), terms, remove_hidden: false }) else {
        s.edit.scan_edit.note = Some(s.edit.error.clone().unwrap_or_else(|| t::scan_edit_not_applied().to_string()));
        return;
    };
    // The chosen system family (so Chinese and the original look survive); empty falls back to a
    // standard font. A typed size overrides the found text's height.
    let family = s.edit.scan_edit.font.text.trim();
    let font = if family.is_empty() {
        edit::FontSpec::Standard(edit::StandardFont::Helvetica)
    } else {
        edit::FontSpec::System(family.to_string())
    };
    let size = match s.edit.scan_edit.size.text.trim().parse::<f64>() {
        Ok(v) if v > 0.0 => v,
        _ => rects.iter().map(|r| (r[3] - r[1]).max(1.0)).fold(f64::INFINITY, f64::min),
    };
    for r in &rects {
        let item = edit::fonts::TextBox {
            text: replace.clone(), rect: *r, font: font.clone(), size,
            line_height: 1.0, color: [0.0, 0.0, 0.0], opacity: 1.0, align: edit::Align::Left,
            rotate_deg: 0.0, under: false, ocg: None, invisible: false, letter_spacing: 0.0,
        };
        if super::apply(s, Op::AddText { page, item }).is_none() {
            s.edit.scan_edit.note = Some(s.edit.error.clone().unwrap_or_else(|| t::scan_edit_not_applied().to_string()));
            return;
        }
    }
    s.edit.scan_edit.note = Some(t::scan_edit_done(hits.len() as u64).to_string());
    if s.trace {
        eprintln!("trace: scan-edit replaced {} occurrence(s) of {:?} on page {}", hits.len(), find, page + 1);
    }
}

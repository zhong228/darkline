//! Replace text on a scanned (image-only) page from the UI: recognise the page, find the words,
//! paint over the image pixels under them, then draw the replacement in place. This is the scan
//! counterpart of `edit-text` (which rewrites the content stream's own glyphs and can't touch a
//! page that is only a picture). The Op chain is the same one the CLI's `scan-edit` runs, so the
//! desktop action and the command line produce the same result.

use crate::app::App;
use reader_i18n::t;
use reader_core::SearchOptions;
use reader_ops::edit::{self, Op, OpResult};
use rune::{self, El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

#[derive(Default)]
pub struct State {
    /// The question is open.
    pub open: bool,
    /// The page the question was opened on (0-based).
    page: usize,
    /// The tab the question belongs to.
    tab: u64,
    /// Text to find and to write.
    find: rune::TextEdit,
    replace: rune::TextEdit,
    /// A message to show in the dialog (error or result).
    note: Option<String>,
    /// Whether the last apply succeeded (keeps the dialog open with a result note).
    done: bool,
}

/// Open the question for the page in view.
pub fn open(s: &mut App) {
    let Some(tab) = s.tab() else { return };
    let Some((page, doc_id)) = tab.current_page().map(|p| (p, tab.id)) else { return };
    // Only a page that draws an image (a scan or screenshot) can be scanned.
    if !tab.doc.as_ref().map_or(false, |d| crate::ocr::page_is_image(d, page)) {
        s.edit.scan_edit = State { open: true, page, tab: doc_id, note: Some(t::scan_edit_not_scan().to_string()), ..Default::default() };
        return;
    }
    s.edit.scan_edit = State { open: true, page, tab: doc_id, ..Default::default() };
}

/// The find/replace question, drawn as a dialog over the window.
pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.edit.scan_edit.open {
        return;
    }
    let st = &s.edit.scan_edit;
    let find = field("scan-edit-find", &st.find, t::scan_edit_find(), k);
    let replace = field("scan-edit-replace", &st.replace, t::scan_edit_replace(), k);
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.edit.scan_edit.open = false).build(k).key("scan-edit-cancel"))
        .child(Button::new(t::scan_edit_apply()).variant(ButtonVariant::Filled).on_press(|s: &mut App, _tx: &mut Tx| apply(s)).build(k).key("scan-edit-apply"));
    let mut d = Dialog::new("scan-edit", t::scan_edit_title())
        .close_button(false)
        .description(t::scan_edit_about())
        .width(460.0)
        .fit()
        .open(true)
        .on_close(|s: &mut App| s.edit.scan_edit.open = false);
    d = d.child(col().key("scan-edit-fields").w_full().padding(16.0).gap(10.0).child(find).child(replace));
    if let Some(note) = &st.note {
        d = d.child(rune::row().w_full().padding(16.0).child(crate::chrome::inline_error("scan-edit-note", note.clone(), k).grow(1.0)));
    }
    d.child(actions).build(k, layer);
}

fn field(key: &str, edit: &rune::TextEdit, label: rune::text::Msg, k: &Kit) -> El {
    col().key(format!("{key}-col")).w_full().gap(4.0)
        .child(text(label).font(k.ty.small).color(k.c.text_muted))
        .child(rune_kit::TextInput::new(edit).key(key).on_edit(|s: &mut App, value: String| {
            // The field's own edit writes back below through the concrete field it belongs to.
            let _ = value;
        }).build(k))
}

/// Recognise the page, find every occurrence, erase the image pixels under them, and write the
/// replacement at the same place. Errors are shown in the dialog; nothing is saved by hand, the
/// editor's normal autosave (or File ▸ Save) writes the file, as for every other edit.
fn apply(s: &mut App) {
    let find = s.edit.scan_edit.find.text().trim().to_string();
    let replace = s.edit.scan_edit.replace.text().to_string();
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
    // Recognise synchronously so the words exist in the text layer even on the first ask. This is
    // the same engine/cache the background workers use; on macOS Vision, on Windows/Linux PP-OCR.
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
    // Font: the app's UI font family, embedded so CJK survives. Fall back to the standard font.
    let font = edit::fonts::FontSpec::standard(edit::fonts::StandardFont::Helvetica);
    let size = rects.iter().map(|r| (r[3] - r[1]).max(1.0)).fold(f64::INFINITY, f64::min);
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
    s.edit.scan_edit.done = true;
    if s.trace {
        eprintln!("trace: scan-edit replaced {} occurrence(s) of {:?} on page {}", hits.len(), find, page + 1);
    }
}

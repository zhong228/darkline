//! WPS-style in-place text editing for scanned (image-only) PDF pages.
//!
//! Two levels, both local and undoable:
//! * **Edit text mode** (`enter_page_edit`, Ribbon ▸ 开始 ▸ 编辑文字 / 扫描件 ▸ 点字编辑):
//!   OCR the page and present every recognised line as an editable text box, like WPS PDF's
//!   「编辑文字」. Click any box to change its words, adjust font/size/bold/colour, drag or resize
//!   it, add or delete boxes; 「退出编辑」 erases the original pixels under every box and writes
//!   all boxes as real PDF text in one batch. Nothing is orphaned when a box is moved.
//! * **Single-word click** (`open_at`, Tool::Text): pick one word, outline it with 8 handles, and
//!   show a floating toolbar. Replacements are kept in `State::edits` so they can be picked again.
//!
//! The Op chain is the same one the CLI's `scan-edit` runs.

use crate::app::App;
use crate::edit::markup::Tool;
use reader_i18n::t;
use reader_ops::edit::{self, Op, OpResult};
use rune::{self, Color, Cursor, Drag, El, Phase, TextEdit, TextStyle, Tx, col, el, row, text};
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
/// Popover surface is 360 pt wide (the kit default max is 320, which clipped earlier versions);
/// its body adds 12 pt padding on each side, leaving exactly 336 pt of inner width.
const POPOVER_W: f32 = 360.0;
const FLOAT_W: f32 = POPOVER_W - 24.0;
/// Size of the 8 selection handles in screen points.
const HANDLE: f32 = 8.0;
/// Smallest box the person can resize to, in page points.
const MIN_BOX: f64 = 12.0;

/// One replacement written by the single-word tool, so it can be picked and changed again.
#[derive(Clone)]
pub struct EditEntry {
    pub id: u64,
    pub page: usize,
    pub rect: [f64; 4],
    pub text: String,
    pub font: usize,
    pub size: f64,
    pub bold: bool,
    pub colour: usize,
}

/// The single word picked on the page, in page space.
#[derive(Clone)]
pub struct Picked {
    pub page: usize,
    pub rect: [f64; 4],
    pub word: String,
    /// `Some(id)` when this box is one of our replacements (re-editing).
    pub edit: Option<u64>,
}

/// One editable text box in WPS-style page edit mode.
#[derive(Clone)]
pub struct EditBox {
    /// Current box (page space), moved or resized by the person.
    pub rect: [f64; 4],
    /// Where the original scanned glyphs sat; always erased on commit.
    pub origin: [f64; 4],
    pub text: String,
    pub original: String,
    pub font: usize,
    pub size: f64,
    pub bold: bool,
    pub colour: usize,
    /// Inline editor when this box is being typed in.
    pub editing: Option<TextEdit>,
    /// Whether the person changed this box's text, style or position (only these are rewritten).
    pub changed: bool,
    /// Sampled paper colour around this box, so erasing and editing match the scan's background.
    pub paper: [f64; 3],
    /// Sampled ink colour of the original glyphs, so rewritten text matches the scan exactly.
    pub ink: [f64; 3],
}

/// WPS-style 「编辑文字」 session for one page.
pub struct PageEdit {
    pub page: usize,
    pub tab: u64,
    pub boxes: Vec<EditBox>,
    pub selected: usize,
    /// False until the person actually clicks a character: entering edit mode never covers or
    /// alters the document (in particular the title), only shows a hairline on hover.
    pub active: bool,
    /// Original boxes of lines deleted during this session, erased on commit.
    pub deleted: Vec<[f64; 4]>,
    grab: Option<Grab>,
    /// Next press on the page creates a new text box.
    pub adding: bool,
    pub hover_handle: Option<usize>,
    pub hover_box: Option<usize>,
    pub note: Option<String>,
    /// True while the page's OCR pass is running; the bar shows progress instead of boxes.
    pub scanning: bool,
}

struct Grab {
    from: [f64; 2],
    start: [f64; 4],
    rect: [f64; 4],
    /// 0..7 for one of the 8 resize handles, `None` to move the whole box.
    handle: Option<usize>,
    room: [f64; 4],
    going: bool,
}

#[derive(Default)]
pub struct State {
    /// The word currently outlined on the page, with its floating toolbar.
    pub picked: Option<Picked>,
    /// Replacement text typed in the floating toolbar.
    pub text: TextEdit,
    /// Font size in points.
    pub size: TextEdit,
    /// Stable editor for the selected text box in WPS page-edit mode (mounted once in the
    /// contextual bar, so clicking a box never recreates or steals the focused editor).
    pub page_text: TextEdit,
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
    /// Replacements written in this tab, for re-editing and dragging.
    edits: Vec<EditEntry>,
    next_id: u64,
    tab: Option<u64>,
    grab: Option<Grab>,
    /// 0..7 for a resize handle under the pointer, 8 for the box body, `None` for outside.
    hover: Option<usize>,
    /// WPS-style whole-page text edit mode.
    pub mode: Option<PageEdit>,
    /// Set when a box is picked so `app::poll` moves keyboard focus to the inline field.
    pub focus_inline: bool,
}

/// Whether a scan-edit text field is active and should receive typing keys.
pub fn typing(s: &App) -> bool {
    s.edit.scan_edit.picked.is_some()
        || s.edit.scan_edit.mode.as_ref().is_some_and(|m| m.active)
}

/// Convert the OCR box height to a matching point size. A CJK glyph fills about 0.9 of its em,
/// and the recogniser's box hugs the glyphs, so the point size is close to the box height: the
/// old 0.72 factor made every rewritten line visibly smaller than the scanned original.
fn fit_size(rect: [f64; 4]) -> f64 {
    ((rect[3] - rect[1]) * 0.95).round().clamp(6.0, 72.0)
}

/// Keep the edit registry on the tab it belongs to; switching tabs never shows another tab's boxes.
fn sync_tab(s: &mut App) {
    let id = s.tab().map(|t| t.id);
    if s.edit.scan_edit.tab == id { return; }
    let st = &mut s.edit.scan_edit;
    st.tab = id;
    st.edits.clear();
    st.picked = None;
    st.grab = None;
    st.hover = None;
    st.mode = None;
}

/// Clear the edit registry: undo/redo replaces the Op chain, so the boxes it wrote may be gone.
pub fn invalidate(s: &mut App) {
    let st = &mut s.edit.scan_edit;
    st.edits.clear();
    st.picked = None;
    st.grab = None;
    st.hover = None;
    st.mode = None;
}

/// A replacement written by this tool whose box contains `pt`.
fn hit_edit(s: &App, page: usize, pt: [f64; 2]) -> Option<Picked> {
    let st = &s.edit.scan_edit;
    let z = s.tab().map_or(1.0, |t| t.view.layout.zoom);
    let tol = (6.0 / z) as f64;
    let e = st.edits.iter().rev().find(|e| {
        e.page == page
            && pt[0] >= e.rect[0] - tol && pt[0] <= e.rect[2] + tol
            && pt[1] >= e.rect[1] - tol && pt[1] <= e.rect[3] + tol
    })?;
    Some(Picked { page, rect: e.rect, word: e.text.clone(), edit: Some(e.id) })
}

/// The word under a page-space point: our own replacements first (so re-editing always works),
/// then the OCR text layer. Only accepts a point actually on a recognised character or within an
/// 8 pt tolerance, so clicking outside the page or in blank margins never picks a word.
pub fn hit_word(s: &mut App, page: usize, pt: [f64; 2]) -> Option<Picked> {
    sync_tab(s);
    if let Some(p) = hit_edit(s, page, pt) { return Some(p); }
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
    Some(Picked { page, rect: [r.x0 as f64, r.y0 as f64, r.x1 as f64, r.y1 as f64], word, edit: None })
}

/// Pick the word at `pt` on `page` for in-place editing. True when one was found.
pub fn open_at(s: &mut App, page: usize, pt: [f64; 2]) -> bool {
    let Some(p) = hit_word(s, page, pt) else { return false };
    let mut text = TextEdit::default();
    text.text = p.word.clone();
    let mut size = TextEdit::default();
    let (font, bold, colour, size_pt) = p.edit.and_then(|id| {
        s.edit.scan_edit.edits.iter().find(|e| e.id == id)
            .map(|e| (e.font, e.bold, e.colour, e.size))
    }).unwrap_or((0, false, 0, fit_size(p.rect)));
    size.text = format!("{:.0}", size_pt);
    let st = &mut s.edit.scan_edit;
    st.picked = Some(p);
    st.text = text;
    st.size = size;
    st.font = font;
    st.bold = bold;
    st.colour = colour;
    true
}

/// Cancel the current pick (called by the Cancel button or a click on blank page space).
pub fn cancel(s: &mut App) {
    s.edit.scan_edit.picked = None;
    s.edit.scan_edit.grab = None;
    s.edit.scan_edit.hover = None;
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

// ---- WPS-style whole-page text edit mode ----

/// Enter WPS-style 「编辑文字」 on the page in view. WPS first scans the whole page with visible
/// progress, then frames every recognised line as an editable text box. Recognition is queued on
/// the OCR worker (never on the UI thread); `tick` turns the result into boxes when it arrives.
pub fn enter_page_edit(s: &mut App) {
    sync_tab(s);
    let Some(tab) = s.tab() else { return };
    let (tab_id, page) = (tab.id, tab.view.vis.current);
    let Some(doc) = tab.doc.clone() else { return };
    // A page the recogniser already knows can be framed at once.
    let ready = doc.text_page(page).ok().is_some_and(|tp| !tp.lines.is_empty());
    {
        let st = &mut s.edit.scan_edit;
        st.picked = None;
        st.grab = None;
        st.page_text = TextEdit::default();
        st.mode = Some(PageEdit { page, tab: tab_id, boxes: Vec::new(), selected: 0,
            active: false, deleted: Vec::new(), grab: None, adding: false,
            hover_handle: None, hover_box: None,
            note: (!ready).then(|| "正在准备识别本页文字…".into()), scanning: !ready });
    }
    if ready {
        build_boxes(s);
    } else {
        crate::ocr::recognize_page(s);
    }
}

/// Build the line boxes once the page's OCR pass is done. Sampling paper and ink from the shown
/// tiles is what makes a later rewrite indistinguishable from the original scan.
fn build_boxes(s: &mut App) {
    let Some(mut m) = s.edit.scan_edit.mode.take() else { return };
    let Some(doc) = s.tab().and_then(|t| t.doc.clone()) else {
        s.edit.scan_edit.mode = Some(m); return;
    };
    let Ok(tp) = doc.text_page(m.page) else {
        s.edit.scan_edit.mode = Some(m); return;
    };
    let mut boxes = Vec::new();
    for line in &tp.lines {
        let text = tp.text_range(line.chars.clone()).trim().to_string();
        if text.is_empty() { continue; }
        let r = line.bbox;
        let rect = [r.x0 as f64 - 0.5, r.y0 as f64 - 0.5, r.x1 as f64 + 0.5, r.y1 as f64 + 0.5];
        let size = fit_size(rect);
        let paper = sample_paper(s, m.page, rect);
        let (ink, coverage) = sample_ink(s, m.page, rect);
        // WPS matches the original typeface: a heavy black-face line stays bold/黑体, body text
        // stays 宋体. Sampled on this machine's real scans: headings ~0.20, body ~0.06.
        let bold = coverage > 0.12;
        let font = if bold { 1 } else { 0 };
        boxes.push(EditBox { rect, origin: rect, text: text.clone(), original: text,
            font, size, bold, colour: 0, editing: None, changed: false, paper, ink });
    }
    m.boxes = boxes;
    m.scanning = false;
    m.note = if m.boxes.is_empty() { Some("这一页没有识别到文字，请先点「识别本页文字」".into()) } else { None };
    s.edit.scan_edit.mode = Some(m);
}

/// Advance a running OCR pass. Called from `app::poll` so the progress is visible and the boxes
/// appear the moment recognition finishes, without ever blocking the UI thread.
pub fn tick(s: &mut App) -> bool {
    let (page, tab_id, old_note) = match s.edit.scan_edit.mode.as_ref() {
        Some(m) if m.scanning => (m.page, m.tab, m.note.clone()),
        _ => return false,
    };
    if s.tab().map(|t| t.id) != Some(tab_id) {
        s.edit.scan_edit.mode = None;
        return true;
    }
    let Some(doc) = s.tab().and_then(|t| t.doc.clone()) else { return false };
    let state = s.ocr.state(doc.id(), page);
    let note = match state {
        Some(crate::ocr::State::Queued) => "正在排队识别本页文字…",
        Some(crate::ocr::State::Running) => "正在扫描本页文字…",
        Some(crate::ocr::State::Failed) | Some(crate::ocr::State::Unavailable) => {
            s.edit.scan_edit.mode = None;
            s.edit.error = Some("文字识别未完成，请先在「扫描件」里点「识别本页文字」".into());
            return true;
        }
        _ => "正在整理识别出的文字…",
    };
    let has_lines = doc.text_page(page).ok().is_some_and(|tp| !tp.lines.is_empty());
    if has_lines || matches!(state, Some(crate::ocr::State::Done(_) | crate::ocr::State::Nothing)) {
        build_boxes(s);
        return true;
    }
    if old_note.as_deref() != Some(note) {
        if let Some(m) = s.edit.scan_edit.mode.as_mut() { m.note = Some(note.into()); }
        return true;
    }
    false
}

/// Leave page edit mode without applying anything.
pub fn cancel_page_edit(s: &mut App) {
    s.edit.scan_edit.mode = None;
}

fn sync_style_from(st: &mut State, b: &EditBox) {
    st.font = b.font;
    st.bold = b.bold;
    st.colour = b.colour;
    st.size.text = format!("{:.0}", b.size);
}

fn selected_box(m: &PageEdit) -> Option<&EditBox> {
    m.boxes.get(m.selected)
}

fn bump_inline(delta: f64) -> impl Fn(&mut App) {
    move |s: &mut App| {
        apply_style_to_selected(s, |b| b.size = (b.size + delta).clamp(6.0, 72.0));
        let v = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or(12.0);
        s.edit.scan_edit.size.text = format!("{:.0}", (v + delta).clamp(6.0, 72.0));
    }
}

fn apply_style_to_selected(s: &mut App, f: impl FnOnce(&mut EditBox)) {
    if let Some(m) = s.edit.scan_edit.mode.as_mut()
        && m.active
        && let Some(b) = m.boxes.get_mut(m.selected)
    {
        f(b);
        b.changed = true;
    }
}

/// Sample the paper colour in a narrow band just outside `rect` from the page's rendered tiles.
/// Skips dark ink so the sampled RGB is the document's background, never pure white by assumption.
fn sample_paper(s: &App, page: usize, rect: [f64; 4]) -> [f64; 3] {
    let Some(tab) = s.tab() else { return [1.0; 3]; };
    if tab.view.layout.zoom * s.scale <= 0.0 { return [1.0; 3]; }
    let (mut sum, mut n) = ([0.0_f64; 3], 0_u64);
    for (key, shown) in &s.tiles {
        if key.page as usize != page { continue; }
        let Some(px) = shown.px.as_ref() else { continue };
        // Every tile carries its own render scale; a preview tile's coordinates are in that
        // scale, so converting the page-space rect with the sharp scale sampled the wrong pixels.
        let rs = key.scale() as f64;
        let (cx, cy) = ((rect[0] + rect[2]) * 0.5 * rs, (rect[1] + rect[3]) * 0.5 * rs);
        let (x0, x1, y0, y1) = (rect[0] * rs, rect[2] * rs, rect[1] * rs, rect[3] * rs);
        let (sx, sy) = (shown.x as f64, shown.y as f64);
        if cx < sx || cx >= sx + shown.w as f64 || cy < sy || cy >= sy + shown.h as f64 { continue; }
        let _ = px.with_rgba(|w, h, rgba| {
            let mut sample = |px: f64, py: f64| {
                let (ix, iy) = ((px - sx).round() as i32, (py - sy).round() as i32);
                if ix < 0 || iy < 0 || ix >= w as i32 || iy >= h as i32 { return; }
                let o = (iy as usize * w as usize + ix as usize) * 4;
                if o + 3 >= rgba.len() { return; }
                let (r, g, b) = (rgba[o], rgba[o + 1], rgba[o + 2]);
                if (r as u32) + (g as u32) + (b as u32) < 450 { return; }
                sum[0] += r as f64; sum[1] += g as f64; sum[2] += b as f64;
                n += 1;
            };
            let mut x = x0;
            while x <= x1 {
                for dy in [3.0, 6.0] { sample(x, y0 - dy); sample(x, y1 + dy); }
                x += 2.0;
            }
            let mut y = y0;
            while y <= y1 {
                for dx in [3.0, 6.0] { sample(x0 - dx, y); sample(x1 + dx, y); }
                y += 2.0;
            }
        });
        break;
    }
    if n == 0 { return [1.0; 3]; }
    [sum[0] / n as f64 / 255.0, sum[1] / n as f64 / 255.0, sum[2] / n as f64 / 255.0]
}

/// Sample the ink colour and stroke weight of the glyphs inside `rect` from the page's rendered
/// tiles. Returns (ink, dark-pixel coverage): the ink keeps the scan's grey/black, and the
/// coverage tells a bold/black-face heading (measured ~0.20 on a real scan) from body text
/// (~0.06), so a rewritten heading is not set in a thin serif face.
fn sample_ink(s: &App, page: usize, rect: [f64; 4]) -> ([f64; 3], f64) {
    let Some(tab) = s.tab() else { return ([0.0; 3], 0.0); };
    if tab.view.layout.zoom * s.scale <= 0.0 { return ([0.0; 3], 0.0); }
    let (mut sum, mut n, mut dark, mut total) = ([0.0_f64; 3], 0_u64, 0_u64, 0_u64);
    for (key, shown) in &s.tiles {
        if key.page as usize != page { continue; }
        let Some(px) = shown.px.as_ref() else { continue };
        // Match the tile's own render scale (see `sample_paper`): preview and sharp tiles both
        // give correct ink colour and stroke coverage this way.
        let rs = key.scale() as f64;
        let (cx, cy) = ((rect[0] + rect[2]) * 0.5 * rs, (rect[1] + rect[3]) * 0.5 * rs);
        let (x0, x1, y0, y1) = (rect[0] * rs, rect[2] * rs, rect[1] * rs, rect[3] * rs);
        let (sx, sy) = (shown.x as f64, shown.y as f64);
        if cx < sx || cx >= sx + shown.w as f64 || cy < sy || cy >= sy + shown.h as f64 { continue; }
        let _ = px.with_rgba(|w, h, rgba| {
            let mut y = y0;
            while y <= y1 {
                let mut x = x0;
                while x <= x1 {
                    let (ix, iy) = ((x - sx).round() as i32, (y - sy).round() as i32);
                    if ix >= 0 && iy >= 0 && ix < w as i32 && iy < h as i32 {
                        let o = (iy as usize * w as usize + ix as usize) * 4;
                        if o + 3 < rgba.len() {
                            let (r, g, b) = (rgba[o], rgba[o + 1], rgba[o + 2]);
                            let (lo, hi) = (r.min(g).min(b), r.max(g).max(b));
                            total += 1;
                            let is_dark = (r as u32) + (g as u32) + (b as u32) < 390;
                            if is_dark { dark += 1; }
                            // Ink, not paper: dark and near-neutral, so a red stamp nearby can't
                            // tint the whole line.
                            if is_dark && (hi - lo) < 70 {
                                sum[0] += r as f64; sum[1] += g as f64; sum[2] += b as f64;
                                n += 1;
                            }
                        }
                    }
                    x += 2.0;
                }
                y += 2.0;
            }
        });
        break;
    }
    let ink = if n == 0 { [0.0; 3] } else {
        [sum[0] / n as f64 / 255.0, sum[1] / n as f64 / 255.0, sum[2] / n as f64 / 255.0]
    };
    let coverage = if total == 0 { 0.0 } else { dark as f64 / total as f64 };
    (ink, coverage)
}

fn box_size_from_edit(s: &App) -> f64 {
    s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or(12.0).clamp(6.0, 72.0)
}

/// Commit the page edit session: only the boxes the person actually changed (or deleted) are
/// erased from the scan and rewritten as PDF text. Untouched lines keep their original pixels and
/// appearance, so a one-word fix never re-types the whole page.
pub fn commit_page_edit(s: &mut App) {
    sync_tab(s);
    let text = s.edit.scan_edit.page_text.text.clone();
    if let Some(m) = s.edit.scan_edit.mode.as_mut()
        && m.active
        && let Some(b) = m.boxes.get_mut(m.selected)
    {
        if b.text != text { b.text = text; b.changed = true; }
    }
    let Some(mut m) = s.edit.scan_edit.mode.take() else { return };
    for b in &mut m.boxes {
        if let Some(te) = b.editing.as_ref() { b.text = te.text.clone(); }
        if b.text != b.original { b.changed = true; }
    }
    let mut areas = Vec::new();
    for b in &m.boxes {
        if !b.changed { continue; }
        areas.push([b.origin[0] - 0.5, b.origin[1] - 0.5, b.origin[2] + 0.5, b.origin[3] + 0.5]);
        if b.rect != b.origin {
            areas.push([b.rect[0] - 0.5, b.rect[1] - 0.5, b.rect[2] + 0.5, b.rect[3] + 0.5]);
        }
    }
    for r in &m.deleted {
        areas.push([r[0] - 0.5, r[1] - 0.5, r[2] + 0.5, r[3] + 0.5]);
    }
    if areas.is_empty() { return; }
    let page_areas = vec![(m.page, areas)];
    // Local paper-inpainted patch: only the touched strip of the scan is redrawn, so the page
    // image is never re-encoded and there is no black block, white patch or frame.
    if super::apply(s, Op::Redact { areas: page_areas, images: vec![], fill: None, terms: vec![], remove_hidden: false, paper_inpaint: true }).is_none() { return; }
    for b in &m.boxes {
        if !b.changed || b.text.trim().is_empty() { continue; }
        let font = chosen_font(b.font, b.bold);
        // Ink sampled from this very line, so the rewrite matches the scan's grey/black exactly.
        let color = b.ink;
        // Fit the rewritten line to the original line's width: CJK glyphs are roughly square, so
        // a small per-character spacing closes the gap without changing the point size. Keep just
        // under the box width so `add_text` never wraps a one-line edit onto a hidden second line.
        let n = b.text.chars().count().max(1);
        let w = (b.rect[2] - b.rect[0]).max(1.0);
        let spacing = ((w * 0.97 - n as f64 * b.size) / (n.saturating_sub(1).max(1) as f64))
            .clamp(-2.0, 8.0);
        let item = edit::fonts::TextBox {
            text: b.text.clone(), rect: b.rect, font: font.clone(), size: b.size, line_height: 1.0,
            color, opacity: 1.0, align: edit::Align::Left, rotate_deg: 0.0,
            under: false, ocg: None, invisible: false, letter_spacing: spacing,
        };
        // A chosen font may be missing on this machine: fall back to a common family so the
        // erased word is never left blank.
        let mut done = false;
        for f in [font.clone(), edit::FontSpec::System("SimSun".into()),
                  edit::FontSpec::System("Microsoft YaHei".into()), edit::FontSpec::System("Arial".into())] {
            let box_item = edit::fonts::TextBox { font: f, ..item.clone() };
            if super::apply(s, Op::AddText { page: m.page, item: box_item }).is_some() {
                done = true;
                break;
            }
        }
        if !done { continue; }
        add_entry(s, EditEntry { id: u64::MAX, page: m.page, rect: b.rect, text: b.text.clone(),
            font: b.font, size: b.size, bold: b.bold, colour: b.colour });
    }
}

/// The contextual WPS-style text-edit bar shown in place of the Ribbon while editing a page.
pub fn page_edit_bar(s: &App, k: &Kit) -> Option<El> {
    let m = s.edit.scan_edit.mode.as_ref()?;
    // WPS scans the page first and shows its progress before any text box appears.
    if m.scanning {
        let note = m.note.as_deref().unwrap_or("正在扫描本页文字…");
        let state = s.tab().and_then(|t| t.doc.as_ref())
            .and_then(|doc| s.ocr.state(doc.id(), m.page));
        let pct = match state {
            Some(crate::ocr::State::Queued) => 0.12,
            Some(crate::ocr::State::Running) => 0.62,
            Some(crate::ocr::State::Done(_)) => 0.92,
            _ => 0.30,
        };
        let row_bar = row().key("page-edit-progress-row").w_full().gap(10.0).center_y().px(14.0).py(10.0)
            .child(text("编辑文字").font(k.ty.body_medium).color(k.c.text_strong))
            .child(el().key("page-edit-rule").w(1.0).h(26.0).fill(k.c.border_muted))
            .child(text(note.to_string()).font(k.ty.small).color(k.c.text_muted))
            .child(el().key("page-edit-progress-fill").w(180.0 * pct).h(6.0).radius(3.0).fill(k.c.border_focus))
            .child(el().key("page-edit-progress-rest").w(180.0 * (1.0 - pct)).h(6.0).radius(3.0).fill(k.c.border_muted))
            .child(Button::new("取消").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
                .on_press(cancel_page_edit).build(k).key("page-edit-scan-cancel"));
        return Some(col().key("page-edit-shell").w_full().min_h(68.0)
            .child(row_bar)
            .child(el().key("page-edit-foot").w_full().h(1.0).fill(k.c.border_muted)));
    }
    let b = selected_box(m);
    let font_at = b.map(|b| b.font).unwrap_or(s.edit.scan_edit.font);
    let bold_at = b.map(|b| b.bold).unwrap_or(s.edit.scan_edit.bold);
    let colour_at = b.map(|b| b.colour).unwrap_or(s.edit.scan_edit.colour);
    // Use the stable `size` editor: a fresh local TextEdit each frame would lose what was typed.
    let size_input = TextInput::new(&s.edit.scan_edit.size).width(Some(52.0))
        .on_edit(|s: &mut App| {
            let v = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or(12.0).clamp(6.0, 72.0);
            apply_style_to_selected(s, |b| b.size = v);
            &mut s.edit.scan_edit.size
        }).build(k).key("page-edit-size-input");
    let bump = |delta: f64| move |s: &mut App| {
        apply_style_to_selected(s, |b| b.size = (b.size + delta).clamp(6.0, 72.0));
        let v = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or(12.0);
        s.edit.scan_edit.size.text = format!("{:.0}", (v + delta).clamp(6.0, 72.0));
    };
    let fonts = row().gap(3.0).center_y().children(FONTS.iter().enumerate().map(|(i, (label, _))| {
        Button::new(*label)
            .variant(if i == font_at { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut App| {
                apply_style_to_selected(s, |b| b.font = i);
                s.edit.scan_edit.font = i;
            })
            .build(k).key(format!("page-edit-font-{i}"))
    }));
    let colours = row().gap(3.0).center_y().children(COLOURS.iter().enumerate().map(|(i, (label, rgb))| {
        let c = *rgb;
        let dot = el().key(format!("page-edit-dot-{i}")).size(12.0, 12.0).radius(6.0)
            .fill(Color { r: c[0] as f32, g: c[1] as f32, b: c[2] as f32, a: 1.0 });
        Button::new(*label)
            .variant(if i == colour_at { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut App| {
                apply_style_to_selected(s, |b| { b.colour = i; b.ink = c; });
                s.edit.scan_edit.colour = i;
            })
            .build(k).key(format!("page-edit-colour-{i}")).child(dot)
    }));
    let actions = row().gap(6.0).center_y()
        .child(Button::new("添加文字")
            .variant(if m.adding { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(|s: &mut App| {
                if let Some(m) = s.edit.scan_edit.mode.as_mut() { m.adding = !m.adding; }
            }).build(k).key("page-edit-add"))
        .child(Button::new("删除文字").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small)
            .on_press(|s: &mut App| delete_selected_box(s)).build(k).key("page-edit-delete"))
        .child(Button::new("取消").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
            .on_press(cancel_page_edit).build(k).key("page-edit-cancel"))
        .child(Button::new("退出编辑").variant(ButtonVariant::Submit).control_size(ControlSize::Small)
            .on_press(|s: &mut App, _tx: &mut Tx| commit_page_edit(s)).build(k).key("page-edit-done"));
    let bar = row().key("page-edit-bar").w_full().gap(8.0).center_y().px(14.0).py(6.0).flex_wrap()
        .child(text("编辑文字").font(k.ty.body_medium).color(k.c.text_strong))
        .child(el().key("page-edit-rule").w(1.0).h(26.0).fill(k.c.border_muted))
        .child(text("字体").font(k.ty.small).color(k.c.text_muted))
        .child(fonts)
        .child(text("字号").font(k.ty.small).color(k.c.text_muted))
        .child(size_input)
        .child(Button::new("A-").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small).on_press(bump(-1.0)).build(k).key("page-edit-size-down"))
        .child(Button::new("A+").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small).on_press(bump(1.0)).build(k).key("page-edit-size-up"))
        .child(Button::new("B").variant(if bold_at { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small).help("加粗")
            .on_press(|s: &mut App| {
                apply_style_to_selected(s, |b| b.bold = !b.bold);
                s.edit.scan_edit.bold = !s.edit.scan_edit.bold;
            }).build(k).key("page-edit-bold"))
        .child(colours)
        .child(el().key("page-edit-rule-2").w(1.0).h(26.0).fill(k.c.border_muted))
        .child(actions);
    Some(col().key("page-edit-shell").w_full().min_h(68.0)
        .child(bar)
        .child(el().key("page-edit-foot").w_full().h(1.0).fill(k.c.border_muted)))
}

fn delete_selected_box(s: &mut App) {
    let Some(m) = s.edit.scan_edit.mode.as_mut() else { return };
    if m.selected < m.boxes.len() {
        let b = m.boxes.remove(m.selected);
        m.deleted.push(b.origin);
        m.selected = m.selected.min(m.boxes.len().saturating_sub(1));
    }
}

/// The 8 handles (page space): NW, NE, SW, SE, N, S, W, E.
fn handle_points(r: &[f64; 4]) -> [[f64; 2]; 8] {
    let [x0, y0, x1, y1] = *r;
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    [[x0, y0], [x1, y0], [x0, y1], [x1, y1], [mx, y0], [mx, y1], [x0, my], [x1, my]]
}

fn handle_at(r: &[f64; 4], pt: [f64; 2], z: f32) -> Option<usize> {
    let reach = ((HANDLE * 0.5 + 3.0) / z).max(4.0) as f64;
    handle_points(r).iter().position(|c| (c[0] - pt[0]).abs() <= reach && (c[1] - pt[1]).abs() <= reach)
}

/// Byte offset of the character nearest `pt` in a line box, for placing the caret where WPS would.
fn caret_at(b: &EditBox, pt: [f64; 2]) -> usize {
    let n = b.text.chars().count();
    if n == 0 { return 0; }
    let w = (b.rect[2] - b.rect[0]).max(1.0);
    let f = ((pt[0] - b.rect[0]) / w).clamp(0.0, 1.0);
    let k = (f * n as f64).round() as usize;
    b.text.char_indices().nth(k).map(|(i, _)| i).unwrap_or(b.text.len())
}

fn inside(r: &[f64; 4], pt: [f64; 2], z: f32) -> bool {
    let t = (4.0 / z) as f64;
    pt[0] >= r[0] - t && pt[0] <= r[2] + t && pt[1] >= r[1] - t && pt[1] <= r[3] + t
}

/// Drag `r` in page space: move the whole box (`handle: None`), or resize one of its 8 handles
/// with width and height independent (WPS text-box style), clamped inside the page.
pub fn moved_rect(r: &[f64; 4], handle: Option<usize>, from: [f64; 2], pt: [f64; 2], area: [f64; 4]) -> [f64; 4] {
    let (dx, dy) = (pt[0] - from[0], pt[1] - from[1]);
    let [x0, y0, x1, y1] = *r;
    match handle {
        None => {
            let (w, h) = (x1 - x0, y1 - y0);
            let nx = (x0 + dx).clamp(area[0], (area[2] - w).max(area[0]));
            let ny = (y0 + dy).clamp(area[1], (area[3] - h).max(area[1]));
            [nx, ny, nx + w, ny + h]
        }
        Some(h) => {
            let left = matches!(h, 0 | 2 | 6);
            let right = matches!(h, 1 | 3 | 7);
            let top = matches!(h, 0 | 1 | 4);
            let bottom = matches!(h, 2 | 3 | 5);
            let nx0 = if left { (x0 + dx).clamp(area[0], x1 - MIN_BOX) } else { x0 };
            let nx1 = if right { (x1 + dx).clamp(x0 + MIN_BOX, area[2]) } else { x1 };
            let ny0 = if top { (y0 + dy).clamp(area[1], y1 - MIN_BOX) } else { y0 };
            let ny1 = if bottom { (y1 + dy).clamp(y0 + MIN_BOX, area[3]) } else { y1 };
            [nx0, ny0, nx1, ny1]
        }
    }
}

fn page_room(s: &App, page: usize) -> [f64; 4] {
    s.tab().and_then(|t| t.view.layout.sizes.get(page).copied())
        .map_or([0.0; 4], |p| [0.0, 0.0, p.w as f64, p.h as f64])
}

fn arm(s: &mut App, page: usize, pt: [f64; 2], handle: Option<usize>) {
    let Some(p) = s.edit.scan_edit.picked.clone().filter(|p| p.page == page) else { return };
    let room = page_room(s, page);
    s.edit.scan_edit.grab = Some(Grab { from: pt, start: p.rect, rect: p.rect, handle, room, going: false });
}

/// Arm a move drag right after a word was picked on the same press.
pub fn arm_drag(s: &mut App, page: usize, pt: [f64; 2]) {
    arm(s, page, pt, None);
}

/// Pointer on the pages while the Edit text tool is active.
pub fn on_drag(s: &mut App, page: usize, pt: [f64; 2], d: &Drag) -> bool {
    if s.edit.mk.tool != Tool::Text && s.edit.scan_edit.mode.is_none() { return false; }
    sync_tab(s);
    let z = s.tab().map_or(1.0, |t| t.view.layout.zoom);
    // Whole-page WPS edit mode takes priority over single-word picking.
    if s.edit.scan_edit.mode.as_ref().is_some_and(|m| m.page == page) {
        let room = page_room(s, page);
        let (cur_font, cur_size, cur_bold, cur_colour) = {
            let st = &s.edit.scan_edit;
            (st.font, box_size_from_edit(s), st.bold, st.colour)
        };
        let mut m = s.edit.scan_edit.mode.take().unwrap();
        let sel = m.selected.min(m.boxes.len().saturating_sub(1));
        m.selected = sel;
        let (add_font, add_size, add_bold, add_colour) = m.boxes.get(sel)
            .map(|b| (b.font, b.size, b.bold, b.colour))
            .unwrap_or((cur_font, cur_size, cur_bold, cur_colour));
        let was_active = m.active;
        let res = match d.phase {
            Phase::Down => {
                if m.adding {
                    m.adding = false;
                    m.active = true;
                    let rect = [pt[0], pt[1], (pt[0] + 80.0).min(room[2]), (pt[1] + 20.0).min(room[3])];
                    m.boxes.push(EditBox { rect, origin: rect, text: String::new(), original: String::new(),
                        font: add_font, size: add_size, bold: add_bold, colour: add_colour,
                        editing: None, changed: true, paper: sample_paper(s, page, rect),
                        ink: sample_ink(s, page, rect).0 });
                    m.selected = m.boxes.len() - 1;
                    s.edit.scan_edit.page_text = TextEdit::default();
                    s.edit.scan_edit.page_text.focused = true;
                    s.edit.scan_edit.focus_inline = true;
                    true
                } else if m.boxes.is_empty() {
                    false
                } else if was_active && let Some(h) = handle_at(&m.boxes[m.selected].rect, pt, z) {
                    let start = m.boxes[m.selected].rect;
                    m.grab = Some(Grab { from: pt, start, rect: start, handle: Some(h), room, going: false });
                    true
                } else if let Some(i) = m.boxes.iter().position(|b| inside(&b.rect, pt, z)) {
                    // WPS frames whole lines/sentences and puts the caret at the clicked word:
                    // the box, its font, size and ink all stay as the original scan had them.
                    m.active = true;
                    m.selected = i;
                    m.boxes[i].paper = sample_paper(s, page, m.boxes[i].rect);
                    sync_style_from(&mut s.edit.scan_edit, &m.boxes[i]);
                    let mut te = TextEdit::new(m.boxes[i].text.clone());
                    let caret = caret_at(&m.boxes[i], pt);
                    te.set_selection(caret, caret);
                    te.focused = true;
                    s.edit.scan_edit.page_text = te;
                    s.edit.scan_edit.focus_inline = true;
                    // Only an already selected box arms a move drag on press; a fresh selection
                    // click never moves anything and goes straight to the typing field.
                    if was_active && i == sel {
                        let start = m.boxes[i].rect;
                        m.grab = Some(Grab { from: pt, start, rect: start, handle: None, room, going: false });
                    }
                    true
                } else {
                    m.active = false;
                    s.edit.scan_edit.page_text.focused = false;
                    s.edit.scan_edit.focus_inline = false;
                    false
                }
            }
            Phase::Move => {
                if let Some(g) = m.grab.as_mut() {
                    g.going |= super::sign::beyond(g.from, pt, z);
                    if g.going {
                        g.rect = moved_rect(&g.start, g.handle, g.from, pt, g.room);
                        if let Some(b) = m.boxes.get_mut(m.selected) {
                            b.rect = g.rect;
                            b.changed = true;
                        }
                    }
                    true
                } else {
                    m.hover_handle = m.boxes.get(m.selected).and_then(|b| handle_at(&b.rect, pt, z))
                        .or_else(|| m.boxes.iter().position(|b| inside(&b.rect, pt, z)).map(|_| 8));
                    m.hover_box = m.boxes.iter().position(|b| inside(&b.rect, pt, z));
                    false
                }
            }
            Phase::Up => {
                if let Some(g) = m.grab.take() {
                    if g.going && super::sign::moved(g.rect, g.start, z) {
                        if let Some(b) = m.boxes.get_mut(m.selected) {
                            b.rect = g.rect;
                            b.changed = true;
                        }
                    }
                    true
                } else {
                    false
                }
            }
        };
        s.edit.scan_edit.mode = Some(m);
        return res;
    }
    if s.edit.mk.tool != Tool::Text { return false; }
    match d.phase {
        Phase::Down => {
            // Already outlined: a handle resizes, the box body moves (never re-picks on the same press).
            if s.edit.scan_edit.picked.as_ref().is_some_and(|p| p.page == page) {
                let rect = s.edit.scan_edit.picked.as_ref().unwrap().rect;
                if let Some(h) = handle_at(&rect, pt, z) {
                    arm(s, page, pt, Some(h));
                    return true;
                }
                if inside(&rect, pt, z) {
                    arm(s, page, pt, None);
                    return true;
                }
            }
            if let Some(p) = hit_edit(s, page, pt) {
                s.edit.scan_edit.picked = Some(p);
                if let Some(id) = s.edit.scan_edit.picked.as_ref().and_then(|p| p.edit)
                    && let Some(e) = s.edit.scan_edit.edits.iter().find(|e| e.id == id)
                {
                    s.edit.scan_edit.text.text = e.text.clone();
                    s.edit.scan_edit.size.text = format!("{:.0}", e.size);
                    s.edit.scan_edit.font = e.font;
                    s.edit.scan_edit.bold = e.bold;
                    s.edit.scan_edit.colour = e.colour;
                }
                arm(s, page, pt, None);
                return true;
            }
            false
        }
        Phase::Move => {
            let st = &mut s.edit.scan_edit;
            if let Some(g) = st.grab.as_mut() {
                g.going |= super::sign::beyond(g.from, pt, z);
                if g.going {
                    g.rect = moved_rect(&g.start, g.handle, g.from, pt, g.room);
                    if let Some(p) = st.picked.as_mut().filter(|p| p.page == page) {
                        p.rect = g.rect;
                    }
                }
                return true;
            }
            st.hover = st.picked.as_ref().filter(|p| p.page == page)
                .and_then(|p| handle_at(&p.rect, pt, z))
                .or_else(|| st.picked.as_ref().filter(|p| p.page == page).filter(|p| inside(&p.rect, pt, z)).map(|_| 8));
            false
        }
        Phase::Up => {
            let z = s.tab().map_or(1.0, |t| t.view.layout.zoom);
            let Some(g) = s.edit.scan_edit.grab.take() else { return false };
            if g.going && super::sign::moved(g.rect, g.start, z) {
                if let Some(p) = s.edit.scan_edit.picked.as_mut().filter(|p| p.page == page) {
                    p.rect = g.rect;
                }
                if let Some(id) = s.edit.scan_edit.picked.as_ref().and_then(|p| p.edit)
                    && let Some(e) = s.edit.scan_edit.edits.iter_mut().find(|e| e.id == id)
                {
                    e.rect = g.rect;
                }
            }
            true
        }
    }
}

/// Cursor over the outlined box's handles and body.
pub fn cursor(s: &App) -> Option<Cursor> {
    if s.edit.mk.tool != Tool::Text && s.edit.scan_edit.mode.is_none() { return None; }
    let st = &s.edit.scan_edit;
    let h = if let Some(g) = st.grab.as_ref().filter(|g| g.going) {
        return Some(match g.handle {
            Some(0) | Some(3) => Cursor::ResizeNwse,
            Some(1) | Some(2) => Cursor::ResizeNesw,
            Some(4) | Some(5) => Cursor::ResizeNs,
            Some(6) | Some(7) => Cursor::ResizeEw,
            _ => Cursor::Grabbing,
        });
    } else if let Some(m) = st.mode.as_ref() { m.hover_handle } else { st.hover };
    match h {
        Some(0) | Some(3) => Some(Cursor::ResizeNwse),
        Some(1) | Some(2) => Some(Cursor::ResizeNesw),
        Some(4) | Some(5) => Some(Cursor::ResizeNs),
        Some(6) | Some(7) => Some(Cursor::ResizeEw),
        Some(8) => Some(Cursor::Move),
        _ => None,
    }
}

/// Overlay on page `i`: WPS-style editable text boxes in page-edit mode, or the single picked
/// word with 8 handles. Anchor key "scan-edit-trigger" pairs with Popover "scan-edit".
pub fn overlay(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    let paper = crate::chrome::kit(false);
    if let Some(m) = s.edit.scan_edit.mode.as_ref().filter(|m| m.page == i) {
        // WPS frames every recognised line with a hairline text box once the scan is done, with a
        // fully transparent body: the original glyphs (and the title) stay exactly where they
        // are, nothing is covered, and the person can click any line to edit it.
        if !m.active {
            if !m.scanning {
                for (n, b) in m.boxes.iter().enumerate() {
                    let [x0, y0, x1, y1] = b.rect.map(|v| v as f32 * z);
                    let hovered = m.hover_box == Some(n);
                    e = e.child(el().key(format!("page-edit-line-{n}"))
                        .absolute(x0, y0).size((x1 - x0).max(8.0), (y1 - y0).max(8.0))
                        .border(1.0, Color { a: if hovered { 0.55 } else { 0.20 }, ..k.c.border_focus }));
                }
            }
            return e;
        }
        if let Some(b) = m.boxes.get(m.selected) {
            let [x0, y0, x1, y1] = b.rect.map(|v| v as f32 * z);
            let w = (x1 - x0).max(40.0);
            let h = (y1 - y0).max(18.0);
            let bg = Color { r: b.paper[0] as f32, g: b.paper[1] as f32, b: b.paper[2] as f32, a: 1.0 };
            // The inline editor uses the sampled ink of this line, so the words look identical to
            // the scanned glyphs underneath while the person types.
            let ink = Color { r: b.ink[0] as f32, g: b.ink[1] as f32, b: b.ink[2] as f32, a: 1.0 };
            // WPS-style inline editor: the words are edited right where they sit on the page,
            // on a paper-matched background, with only a thin focus line and 8 handles.
            let style = TextStyle { size: (b.size as f32 * z).max(8.0), weight: if b.bold { 700.0 } else { 400.0 }, line_height: h, ..k.ty.ui };
            let field = TextInput::new(&s.edit.scan_edit.page_text)
                .text_style(style)
                .on_edit(|s: &mut App| &mut s.edit.scan_edit.page_text)
                .on_change(|s: &mut App, _tx: &mut Tx| {
                    let text = s.edit.scan_edit.page_text.text.clone();
                    if let Some(m) = s.edit.scan_edit.mode.as_mut()
                        && let Some(b) = m.boxes.get_mut(m.selected)
                    {
                        b.text = text;
                        b.changed = true;
                    }
                })
                .build(k)
                .key("scan-edit-inline-input")
                .absolute(x0, y0).w(w).h(h)
                .px(0.0).py(0.0)
                .fill(bg).color(ink)
                .caret(ink, k.selection())
                .border(1.0, k.c.border_focus);
            e = e.child(field);
            // Compact contextual strip right above the box (font, size, bold, colour, done).
            let font = FONTS[b.font.min(FONTS.len() - 1)].0;
            let mut mini = row().key("scan-edit-inline-bar").gap(3.0).center_y()
                .px(6.0).py(3.0).radius(k.radius.md).fill(k.c.surface_raised).border(1.0, k.c.border_base)
                .child(Button::new(font).variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small)
                    .help("切换字体").on_press(|s: &mut App| {
                        apply_style_to_selected(s, |b| b.font = (b.font + 1) % FONTS.len());
                        let f = s.edit.scan_edit.mode.as_ref().and_then(|m| m.boxes.get(m.selected)).map(|b| b.font).unwrap_or(0);
                        s.edit.scan_edit.font = f;
                    }).build(k).key("scan-edit-inline-font"))
                .child(Button::new("A-").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small)
                    .on_press(bump_inline(-1.0)).build(k).key("scan-edit-inline-smaller"))
                .child(text(format!("{:.0}", b.size)).font(k.ty.small).color(k.c.text_base))
                .child(Button::new("A+").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small)
                    .on_press(bump_inline(1.0)).build(k).key("scan-edit-inline-bigger"))
                .child(Button::new("B").variant(if b.bold { ButtonVariant::Submit } else { ButtonVariant::GhostMuted })
                    .control_size(ControlSize::Small).help("加粗")
                    .on_press(|s: &mut App| {
                        apply_style_to_selected(s, |b| b.bold = !b.bold);
                        s.edit.scan_edit.bold = !s.edit.scan_edit.bold;
                    }).build(k).key("scan-edit-inline-bold"));
            for (ci, (_, rgb)) in COLOURS.iter().enumerate() {
                let c = Color { r: rgb[0] as f32, g: rgb[1] as f32, b: rgb[2] as f32, a: 1.0 };
                mini = mini.child(el().key(format!("scan-edit-inline-colour-{ci}")).size(14.0, 14.0).radius(7.0)
                    .fill(c).border(1.0, k.c.border_base).cursor(Cursor::Pointer)
                    .on_press(move |s: &mut App| {
                        let rgb = COLOURS[ci].1;
                        apply_style_to_selected(s, |b| { b.colour = ci; b.ink = rgb; });
                        s.edit.scan_edit.colour = ci;
                    }));
            }
            mini = mini.child(Button::new("完成").variant(ButtonVariant::Submit).control_size(ControlSize::Small)
                .on_press(|s: &mut App, _tx: &mut Tx| commit_page_edit(s)).build(k).key("scan-edit-inline-done"));
            let bar_y = (y0 - 34.0).max(2.0);
            e = e.child(mini.absolute((x0 - 2.0).max(2.0), bar_y));
            let pts = handle_points(&[x0 as f64, y0 as f64, x1 as f64, y1 as f64]);
            for (n, c) in pts.iter().enumerate() {
                let cur = match n {
                    0 | 3 => Cursor::ResizeNwse,
                    1 | 2 => Cursor::ResizeNesw,
                    4 | 5 => Cursor::ResizeNs,
                    _ => Cursor::ResizeEw,
                };
                e = e.child(
                    el().key(format!("scan-handle-{n}"))
                        .absolute(c[0] as f32 - HANDLE / 2.0, c[1] as f32 - HANDLE / 2.0)
                        .size(HANDLE, HANDLE).radius(1.5)
                        .fill(paper.c.bg_base).border(1.5, k.c.border_focus)
                        .cursor(cur),
                );
            }
        }
        return e;
    }
    let Some(p) = s.edit.scan_edit.picked.as_ref().filter(|p| p.page == i) else { return e };
    let [x0, y0, x1, y1] = p.rect.map(|v| v as f32 * z);
    let w = (x1 - x0 + 4.0).max(12.0);
    let h = (y1 - y0 + 4.0).max(12.0);
    e = e.child(
        el().key("scan-edit-trigger")
            .absolute(x0 - 2.0, y0 - 2.0).size(w, h).radius(2.0)
            .fill(Color { a: 0.12, ..k.c.border_focus })
            .border(1.5, k.c.border_focus)
            .cursor(Cursor::Move),
    );
    let pts = handle_points(&[x0 as f64, y0 as f64, x1 as f64, y1 as f64]);
    for (n, c) in pts.iter().enumerate() {
        let cur = match n {
            0 | 3 => Cursor::ResizeNwse,
            1 | 2 => Cursor::ResizeNesw,
            4 | 5 => Cursor::ResizeNs,
            _ => Cursor::ResizeEw,
        };
        e = e.child(
            el().key(format!("scan-handle-{n}"))
                .absolute(c[0] as f32 - HANDLE / 2.0, c[1] as f32 - HANDLE / 2.0)
                .size(HANDLE, HANDLE).radius(1.5)
                .fill(paper.c.bg_base).border(1.5, k.c.border_focus)
                .cursor(cur),
        );
    }
    e
}

/// WPS-style floating toolbar for a single picked word; every row uses the exact inner width of
/// the 360 pt Popover so no button can spill past the surface.
pub fn floating(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if s.edit.scan_edit.mode.is_some() { return; }
    let st = &s.edit.scan_edit;
    let Some(p) = st.picked.as_ref() else { return };
    let _ = p;
    let text = TextInput::new(&st.text).width(Some(FLOAT_W - 16.0)).autofocus()
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.text).build(k).key("scan-float-text");
    let mut size = TextEdit::default();
    size.text = st.size.text.clone();
    let size = TextInput::new(&size).width(Some(56.0))
        .on_edit(|s: &mut App| &mut s.edit.scan_edit.size).build(k).key("scan-float-size");
    let bump = |delta: f64| move |s: &mut App| {
        let v = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or(12.0);
        s.edit.scan_edit.size.text = format!("{:.0}", (v + delta).clamp(6.0, 72.0));
    };
    let size_row = row().gap(3.0).center_y()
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
    let actions = row().w(FLOAT_W).gap(8.0).justify_end().mt(2.0)
        .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
            .on_press(cancel).build(k).key("scan-float-cancel"))
        .child(Button::new(t::scan_edit_apply()).variant(ButtonVariant::Submit).control_size(ControlSize::Small)
            .on_press(|s: &mut App, _tx: &mut Tx| apply_picked(s)).build(k).key("scan-float-apply"));
    let body = col().key("scan-float-body").gap(8.0).w(FLOAT_W)
        .child(field("替换文字", text, "scan-text"))
        .child(field("字号", size_row, "scan-size"))
        .child(field("字体", fonts, "scan-font"))
        .child(row().gap(8.0).center_y()
            .child(field("加粗", bold, "scan-bold"))
            .child(field("颜色", colours, "scan-colour")))
        .child(rune::text("拖动选框可移动或调整大小，改完可再次点选修改")
            .font(k.ty.small).color(k.c.text_muted))
        .child(actions);
    let _ = Popover::new("scan-edit")
        .label(t::scan_edit_title())
        .trigger(el())
        .open(true)
        .placement(Placement::BottomStart)
        .width(POPOVER_W)
        .padding(12.0)
        .child(body)
        .build(k, layer);
}

/// Font family matching the chosen font and bold state.
fn chosen_font(i: usize, bold: bool) -> edit::FontSpec {
    let name = if bold && i == 0 { "SimHei" } else { FONTS.get(i).map(|f| f.1).unwrap_or("SimSun") };
    edit::FontSpec::System(name.to_string())
}

fn add_entry(s: &mut App, mut e: EditEntry) {
    let st = &mut s.edit.scan_edit;
    if let Some(old) = st.edits.iter_mut().find(|old| e.id != u64::MAX && old.id == e.id) {
        *old = e;
    } else {
        e.id = st.next_id;
        st.next_id += 1;
        st.edits.push(e);
    }
}

/// Erase only the picked word's image pixels (and any replacement previously written there) and
/// write the replacement in its box.
fn apply_picked(s: &mut App) {
    sync_tab(s);
    let Some(p) = s.edit.scan_edit.picked.clone() else { return };
    let text = s.edit.scan_edit.text.text.trim().to_string();
    if text.is_empty() { return; }
    let r = [p.rect[0] - 0.5, p.rect[1] - 0.5, p.rect[2] + 0.5, p.rect[3] + 0.5];
    let areas = vec![(p.page, vec![r])];
    let Some(OpResult::Redacted(_)) = super::apply(s, Op::Redact {
        areas, images: vec![], fill: None, terms: vec![], remove_hidden: false, paper_inpaint: true,
    }) else { return };
    let font = chosen_font(s.edit.scan_edit.font, s.edit.scan_edit.bold);
    let size = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or_else(|_| fit_size(p.rect)).clamp(6.0, 72.0);
    let color = COLOURS.get(s.edit.scan_edit.colour).map(|c| c.1).unwrap_or([0.0, 0.0, 0.0]);
    let item = edit::fonts::TextBox {
        text: text.clone(), rect: p.rect, font: font.clone(), size, line_height: 1.0, color, opacity: 1.0,
        align: edit::Align::Left, rotate_deg: 0.0, under: false, ocg: None, invisible: false, letter_spacing: 0.0,
    };
    // A chosen system font may be absent on this machine: try the next common family before
    // giving up, so the erased word is never left blank.
    let mut candidates = vec![font];
    for fallback in ["SimSun", "Microsoft YaHei", "Arial"] {
        let f = edit::FontSpec::System(fallback.into());
        if !candidates.contains(&f) { candidates.push(f); }
    }
    let mut done = false;
    for f in candidates {
        let box_item = edit::fonts::TextBox { font: f, ..item.clone() };
        if super::apply(s, Op::AddText { page: p.page, item: box_item }).is_some() {
            done = true;
            break;
        }
    }
    if done {
        add_entry(s, EditEntry {
            id: p.edit.unwrap_or(u64::MAX), page: p.page, rect: p.rect, text,
            font: s.edit.scan_edit.font, size, bold: s.edit.scan_edit.bold, colour: s.edit.scan_edit.colour,
        });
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
    if super::apply(s, Op::Redact { areas, images: vec![], fill: None, terms: vec![], remove_hidden: false, paper_inpaint: true }).is_none() { return; }
    let font = chosen_font(s.edit.scan_edit.font, s.edit.scan_edit.bold);
    let size = s.edit.scan_edit.size.text.trim().parse::<f64>().unwrap_or_else(|_| fit_size(rects[0])).clamp(6.0, 72.0);
    let color = COLOURS.get(s.edit.scan_edit.colour).map(|c| c.1).unwrap_or([0.0, 0.0, 0.0]);
    for r in &rects {
        let item = edit::fonts::TextBox { text: replace.clone(), rect: *r, font: font.clone(), size,
            line_height: 1.0, color, opacity: 1.0, align: edit::Align::Left,
            rotate_deg: 0.0, under: false, ocg: None, invisible: false, letter_spacing: 0.0 };
        if super::apply(s, Op::AddText { page, item }).is_none() { return; }
        add_entry(s, EditEntry { id: u64::MAX, page, rect: *r, text: replace.clone(),
            font: s.edit.scan_edit.font, size, bold: s.edit.scan_edit.bold, colour: s.edit.scan_edit.colour });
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
        app.edit.scan_edit.picked = Some(Picked { page: 0, rect: [10.0, 20.0, 60.0, 40.0], word: "HELLO".into(), edit: None });
        let _ = overlay(&app, 0, 1.0, &k, el());
        floating(&app, &k, &mut layer);
        assert!(!layer.is_empty(), "a picked word must mount the floating toolbar");
    }

    #[test]
    fn ocr_box_height_maps_to_matching_point_size() {
        assert_eq!(fit_size([0.0, 0.0, 20.0, 20.0]), 19.0);
        assert_eq!(fit_size([0.0, 0.0, 30.0, 30.0]), 29.0);
    }

    #[test]
    fn font_choices_map_to_system_families() {
        assert_eq!(chosen_font(0, false), edit::FontSpec::System("SimSun".into()));
        assert_eq!(chosen_font(0, true), edit::FontSpec::System("SimHei".into()));
        assert_eq!(chosen_font(2, false), edit::FontSpec::System("Microsoft YaHei".into()));
        assert_eq!(FONTS.len(), 5);
        assert_eq!(COLOURS.len(), 3);
    }

    #[test]
    fn box_drag_moves_and_resizes_independently() {
        let room = [0.0, 0.0, 600.0, 800.0];
        let r = [100.0, 100.0, 150.0, 120.0];
        assert_eq!(moved_rect(&r, None, [110.0, 110.0], [130.0, 130.0], room), [120.0, 120.0, 170.0, 140.0]);
        assert_eq!(moved_rect(&r, Some(7), [150.0, 110.0], [190.0, 110.0], room), [100.0, 100.0, 190.0, 120.0]);
        assert_eq!(moved_rect(&r, Some(5), [125.0, 120.0], [125.0, 150.0], room), [100.0, 100.0, 150.0, 150.0]);
        assert_eq!(moved_rect(&r, None, [110.0, 110.0], [-500.0, -500.0], room), [0.0, 0.0, 50.0, 20.0]);
    }

    #[test]
    fn eight_handles_and_overlaid_frame() {
        let mut app = crate::app::init_headless();
        let k = crate::chrome::kit(false);
        app.edit.scan_edit.picked = Some(Picked { page: 0, rect: [10.0, 20.0, 60.0, 40.0], word: "协".into(), edit: None });
        let e = overlay(&app, 0, 1.0, &k, el());
        assert_eq!(e.children.len(), 9);
        assert_eq!(handle_points(&[0.0, 0.0, 10.0, 20.0]).len(), 8);
        assert_eq!(handle_at(&[10.0, 20.0, 60.0, 40.0], [10.0, 20.0], 1.0), Some(0));
        assert_eq!(handle_at(&[10.0, 20.0, 60.0, 40.0], [35.0, 20.0], 1.0), Some(4));
        assert_eq!(handle_at(&[10.0, 20.0, 60.0, 40.0], [35.0, 30.0], 1.0), None);
    }

    #[test]
    fn written_edit_can_be_picked_again_with_its_style() {
        let mut app = crate::app::init_headless();
        app.edit.scan_edit.tab = Some(0);
        app.edit.scan_edit.next_id = 1;
        add_entry(&mut app, EditEntry { id: u64::MAX, page: 0, rect: [40.0, 50.0, 90.0, 70.0],
            text: "完".into(), font: 4, size: 11.0, bold: true, colour: 1 });
        let p = hit_edit(&app, 0, [60.0, 60.0]).expect("the replaced word is pickable");
        assert_eq!(p.word, "完");
        assert_eq!(p.edit, Some(1));
        assert_eq!(p.rect, [40.0, 50.0, 90.0, 70.0]);
        assert!(hit_edit(&app, 0, [200.0, 200.0]).is_none());
    }

    #[test]
    fn page_edit_mode_shows_all_boxes_and_contextual_bar() {
        let mut app = crate::app::init_headless();
        let k = crate::chrome::kit(false);
        assert!(page_edit_bar(&app, &k).is_none());
        app.edit.scan_edit.tab = Some(0);
        app.edit.scan_edit.mode = Some(PageEdit { page: 0, tab: 0,
            boxes: vec![
                EditBox { rect: [10.0, 20.0, 80.0, 40.0], origin: [10.0, 20.0, 80.0, 40.0],
                    text: "第一条".into(), original: "第一条".into(), font: 0, size: 14.0,
                    bold: false, colour: 0, editing: None, changed: false, paper: [1.0; 3], ink: [0.0; 3] },
                EditBox { rect: [10.0, 50.0, 80.0, 70.0], origin: [10.0, 50.0, 80.0, 70.0],
                    text: "第二条".into(), original: "第二条".into(), font: 0, size: 14.0,
                    bold: false, colour: 0, editing: None, changed: false, paper: [1.0; 3], ink: [0.0; 3] },
            ], selected: 0, active: true, deleted: Vec::new(), grab: None, adding: false, hover_handle: None, hover_box: None, note: None, scanning: false });
        let e = overlay(&app, 0, 1.0, &k, el());
        assert_eq!(e.children.len(), 2 + 8, "inline editor, compact format bar and 8 handles are drawn");
        assert!(page_edit_bar(&app, &k).is_some(), "contextual edit bar replaces the ribbon");
        let mut layer = Vec::new();
        floating(&app, &k, &mut layer);
        assert!(layer.is_empty(), "page-edit mode uses the contextual bar, not a popover");
        apply_style_to_selected(&mut app, |b| { b.text = "改好".into(); b.font = 2; b.bold = true; });
        let m = app.edit.scan_edit.mode.as_ref().unwrap();
        assert_eq!(m.boxes[0].text, "改好");
        assert_eq!(m.boxes[0].font, 2);
        assert!(m.boxes[0].bold);
        assert!(m.boxes[0].changed);
        assert_eq!(m.boxes[1].text, "第二条", "editing one box leaves others untouched");
        assert!(!m.boxes[1].changed, "untouched box keeps its original pixels on commit");
        assert_eq!(sample_paper(&app, 0, [10.0, 20.0, 80.0, 40.0]), [1.0; 3], "headless defaults to white");
    }

    #[test]
    fn entering_page_edit_never_covers_or_changes_the_document() {
        let mut app = crate::app::init_headless();
        let k = crate::chrome::kit(false);
        app.edit.scan_edit.tab = Some(0);
        app.edit.scan_edit.mode = Some(PageEdit { page: 0, tab: 0,
            boxes: vec![EditBox { rect: [10.0, 20.0, 80.0, 40.0], origin: [10.0, 20.0, 80.0, 40.0],
                text: "劳动合同".into(), original: "劳动合同".into(), font: 0, size: 14.0,
                bold: false, colour: 0, editing: None, changed: false, paper: [1.0; 3], ink: [0.0; 3] }],
            selected: 0, active: false, deleted: Vec::new(), grab: None, adding: false,
            hover_handle: None, hover_box: None, note: None, scanning: false });
        // Every recognised line gets a hairline frame, transparent body, no fill and no handles
        // until the person clicks one: the document itself is never covered or changed.
        assert_eq!(overlay(&app, 0, 1.0, &k, el()).children.len(), 1);
        assert!(page_edit_bar(&app, &k).is_some());
        apply_style_to_selected(&mut app, |b| b.changed = true);
        assert!(!app.edit.scan_edit.mode.as_ref().unwrap().boxes[0].changed,
            "style buttons before selection must not mark the title as changed");
    }

    #[test]
    fn popover_inner_width_fits_surface() {
        assert_eq!(POPOVER_W - 24.0, FLOAT_W);
        assert!(FLOAT_W <= 336.0, "Popover surface is 360 pt with 12 pt padding each side");
    }
}

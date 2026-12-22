//! `scan-edit`: replace text on a scanned (image-only) PDF page. The page is recognised with
//! OCR, every occurrence of `find` is located in its text layer (which carries word boxes), the
//! image pixels under those boxes are painted over, and the replacement is drawn in the same
//! place. This is the scan counterpart of `edit-text` (which rewrites the content stream's own
//! glyphs and so cannot touch a page that is only a picture).

use crate::Global;
use crate::cmd::draw::font_from;
use crate::cmd::edit::{open, save_doc};
use crate::cmd::ocr::{self, OcrMode, OcrOpts};
use crate::input::Input;
use crate::out::{Fail, print_json};
use crate::secret::PasswordArgs;
use crate::write::{WriteOpts, report};
use clap::Args;
use reader_core::{Rect, SearchOptions};
use reader_ops::edit::{self, Op};
use std::collections::BTreeMap;

#[derive(Args, Debug)]
pub struct ScanEditArgs {
    /// The scanned PDF.
    pub file: String,
    /// The page (1-based).
    #[arg(short, long)]
    pub page: usize,
    /// The text to find in the recognised page (case-insensitive).
    #[arg(long, allow_hyphen_values = true)]
    pub find: String,
    /// The replacement text.
    #[arg(long, allow_hyphen_values = true)]
    pub replace: String,
    #[command(flatten)]
    pub ocr_opts: OcrOpts,
    /// A standard font's name or a system family for the replacement text.
    #[arg(long)]
    pub font: Option<String>,
    /// A TTF/OTF to embed for the replacement text (needed for CJK on some systems).
    #[arg(long, value_name = "PATH")]
    pub font_file: Option<String>,
    #[arg(long, default_value_t = 0)]
    pub font_index: u32,
    /// Font size, points. When 0, the height of the found text is used.
    #[arg(long, default_value_t = 0.0)]
    pub size: f64,
    /// A name (black, red...) or #rrggbb; default matches the page's black ink.
    #[arg(long)]
    pub color: Option<String>,
    #[command(flatten)]
    pub password: PasswordArgs,
    #[command(flatten)]
    pub write: WriteOpts,
    #[arg(long)]
    pub json: bool,
}

pub fn run(a: &ScanEditArgs, g: &Global) -> Result<(), Fail> {
    if a.find.is_empty() {
        return Err(Fail::usage("--find can't be empty"));
    }
    let input = Input::open(&a.file, a.password.get()?)?;
    let core = input.doc()?;
    let n = core.page_count();
    let page = a.page.checked_sub(1).filter(|p| *p < n).ok_or_else(|| Fail::usage(format!("page {} is not in the document ({n} pages)", a.page)))?;
    // Recognise this page so its text layer carries word boxes.
    let _ = ocr::prepare(&core, &[page], OcrMode::Force, &a.ocr_opts)?;
    let tp = core.text_page(page)?;
    let hits = tp.find(&a.find, SearchOptions::default());
    if hits.is_empty() {
        return Err(Fail::new("scan_edit_not_found", 3, format!("{:?} was not recognised on page {}", a.find, a.page)).hint("check the text with `jianji text --ocr force --detail words`"));
    }
    // Match rectangles, merged when characters of one occurrence touch.
    let mut rects: Vec<[f64; 4]> = Vec::new();
    for h in &hits {
        for r in tp.range_rects(h.start..h.end) {
            let rect = [r.x0 as f64 - 0.5, r.y0 as f64 - 0.5, r.x1 as f64 + 0.5, r.y1 as f64 + 0.5];
            rects.push(rect);
        }
    }
    let areas: Vec<(usize, Vec<[f64; 4]>)> = vec![(page, rects.clone())];
    // Font and colour for the replacement.
    let font = font_from(&a.font, &a.font_file, a.font_index)?;
    let color = match &a.color { Some(c) => crate::cmd::render::parse_color(c)?, None => [0.0, 0.0, 0.0] };
    let size = if a.size > 0.0 { a.size } else {
        rects.iter().map(|r| (r[3] - r[1]).max(1.0)).fold(f64::INFINITY, f64::min)
    };
    let mut doc = open(&input, a.password.get()?)?;
    // Paint over the images under the found boxes, in white so the replacement reads clearly.
    let images = edit::redact::images_under(&doc, &areas).map_err(Fail::from)?;
    let terms: Vec<String> = vec![a.find.clone()];
    doc.apply(Op::Redact { areas: areas.clone(), images, fill: Some([1.0, 1.0, 1.0]), terms, remove_hidden: false }).map_err(Fail::from)?;
    // Draw the replacement at each box, top-left aligned, sized to the box.
    for r in &rects {
        let item = edit::fonts::TextBox {
            text: a.replace.clone(),
            rect: *r,
            font: font.clone(),
            size,
            line_height: 1.0,
            color,
            opacity: 1.0,
            align: edit::Align::Left,
            rotate_deg: 0.0,
            under: false,
            ocg: None,
            invisible: false,
            letter_spacing: 0.0,
        };
        doc.apply(Op::AddText { page, item }).map_err(Fail::from)?;
    }
    let out = a.write.target(&a.file, std::slice::from_ref(&a.file))?;
    let tmp = if out == "-" { reader_core::private::create_in(&std::env::temp_dir(), ".scanedit-", ".pdf") } else { reader_ops::pdf::durable::create_beside(std::path::Path::new(&out), "scanedit") }.map_err(Fail::write)?.0;
    let tmp_s = tmp.to_string_lossy().into_owned();
    let _cleanup = crate::cmd::redact::TmpFile(tmp.clone());
    let mut w = a.write.clone();
    w.dry_run = false;
    w.in_place = false;
    let keep = reader_ops::pdf::crypt::kept(doc.source(0)).map_err(Fail::from)?;
    let o = edit::SaveOptions { encrypt: keep, ..Default::default() };
    let written = save_doc(&doc, &tmp_s, false, &w, o, n)?;
    if a.json {
        print_json(&serde_json::json!({"file": a.file, "page": a.page, "find": a.find, "replace": a.replace, "occurrences": hits.len(), "size": size, "written": written.path}));
    } else {
        println!("replaced {} occurrence(s) of {:?} on page {} with {:?}", hits.len(), a.find, a.page, a.replace);
    }
    report(&w, &written);
    Ok(())
}

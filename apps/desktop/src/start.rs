//! The start screen: the window with no document, and a split's new pane under its chooser.
//! 简极Office's stroke, dimmed, over what to do: with no recent files (the browser, which keeps
//! none, always starts so) a card to drop PDFs on over Open…, Scan…, New blank, Merge PDFs… and Try the
//! sample; with some, their first pages (recents.rs) beside a tile to drop more on. The maker's
//! wordmark at the foot, as About's. The owner's choice of 2026-12-11 (directions A and C).

use crate::app::App;
use crate::brand;
use reader_i18n::t;
use crate::chrome::TITLE;
use rune::{Color, Cursor, El, SurfaceFit, Tx, col, el, icon, row, text};
use rune_kit::shell::SidebarRow;
use rune_kit::{Button, ButtonVariant, Kit};
use rune_theme_opencode::icons as ic;
use std::path::{Path, PathBuf};

/// The sample both phone apps offer (scripts/mobile-sample.sh): 1.6 KB, so the browser carries it too.
const SAMPLE: &[u8] = include_bytes!("../../sample/Sample.pdf");
/// Its file name, wherever it's kept.
const SAMPLE_NAME: &str = "Sample.pdf";
/// The stroke's widest, and the room kept beside it.
const STROKE_W: f32 = 520.0;
const STROKE_GAP: f32 = 44.0;
/// The drop card with no recent files.
const DROP: [f32; 2] = [520.0, 212.0];
/// One recent file's card, and the shelf's (the thumbnails' own proportions, `recents::THUMB`).
const ONE: [f32; 2] = [140.0, 181.0];
const SHELF: [f32; 2] = [116.0, 150.0];
const SHELF_GAP: f32 = 24.0;
/// The maker's wordmark: its width, its distance from the foot, and the room it takes. It goes
/// in a pane lower than `MAKER_MIN_H` and in a split's pane, where it would crowd what's above.
const MAKER_W: f32 = 68.0;
const MAKER_FOOT: f32 = 18.0;
const MAKER_MIN_H: f32 = 520.0;
/// Room kept at the pane's sides.
const SIDE: f32 = 24.0;

#[derive(Default)]
pub struct Start {
    /// The pointer is on the maker's wordmark: it shows stronger.
    maker_hover: bool,
    /// What the person is looking for among their files, in the hub's search.
    pub query: rune::TextEdit,
}

/// The start screen, `top` over it (a split's chooser: the open tabs and This Document).
pub fn view(s: &App, k: &Kit, top: Option<El>) -> El {
    return hub(s, k, top);
    #[allow(unreachable_code)]
    let dark = k.dark;
    let [w, h] = rune::memo::layout_size("empty").unwrap_or(s.viewport);
    let split = top.is_some();
    let content = match s.recent.len() {
        0 => fresh(s, k, w, dark),
        _ => match shelf(s, k, w, dark) {
            Some(e) => e,
            None => rows(s, k, w),
        },
    };
    let stroke_w = STROKE_W.min(w - 2.0 * SIDE);
    let stroke_h = stroke_w * STROKE_ASPECT;
    let maker = !split && h >= MAKER_MIN_H && w >= 2.0 * MAKER_W + 2.0 * SIDE;
    let foot = if maker { MAKER_FOOT + MAKER_W * MAKER_ASPECT + MAKER_FOOT } else { 0.0 };
    // The stroke only where it has its room over the rest, which never moves for it.
    let shown = !split && stroke_w >= 160.0 && h - foot >= content_h(s, k, w) + stroke_h + STROKE_GAP + 2.0 * SIDE;
    col()
        .key("empty")
        // The interface's direction (it sits in the pages' viewport, which keeps left to right).
        .dir(crate::i18n::direction())
        .w_full()
        .h_full()
        .px(SIDE)
        .items_center()
        .child(el().grow(1.0))
        .children(top)
        .children(split.then(|| el().h(28.0)))
        .children(shown.then(|| stroke(k, dark, stroke_w)))
        .children(shown.then(|| el().h(STROKE_GAP)))
        .child(content)
        .child(el().grow(1.0))
        .children(maker.then(|| col().items_center().pb(MAKER_FOOT).pt(MAKER_FOOT).child(wordmark(s, k, dark))))
}

/// The heights `view` lays out under the stroke, to tell whether it fits: what `fresh`,
/// `shelf` and `rows` build, near enough.
fn content_h(s: &App, k: &Kit, w: f32) -> f32 {
    let actions = 32.0 * layout_actions(s, k, w).len() as f32 + 8.0;
    match s.recent.len() {
        0 => DROP[1] + 24.0 + actions,
        1 => 22.0 + ONE[1] + 46.0 + 32.0 + actions,
        n => 22.0 + SHELF[1] + 46.0 + if fit(w, n) < n { 30.0 } else { 0.0 } + 28.0 + actions,
    }
}

// ---- Three-pane Office Hub (initial concept, 2026-12-25) ----

/// The window width the hub's rail beside the files needs before it is worth
/// showing: under it, that room goes to the files instead.
const RAIL_MIN: f32 = 920.0;
/// The rail's own width.
const RAIL_W: f32 = 196.0;

/// The new-document menu, under the button `at`.
///
/// "New" means a document, a spreadsheet or a PDF, and one button cannot be
/// right every time: the menu says which one, and picks it.
fn new_menu(s: &mut App, _tx: &mut Tx, at: &str) {
    use crate::own_menu::{At, Item, Row};
    let rows = vec![
        Row::Item(Item::new("hub-new-doc", t::hub_new_word())),
        Row::Item(Item::new("hub-new-sheet", t::hub_new_sheet())),
        Row::Item(Item::new("hub-new-pdf", t::hub_new_pdf())),
    ];
    crate::own_menu::open(s, t::hub_new(), rows, At::Under(at.into()), |s, id, tx| {
        let cmd = match id {
            "hub-new-doc" => "office-new-doc",
            "hub-new-sheet" => "office-new-sheet",
            _ => "office-new-pdf",
        };
        if let Some(c) = crate::commands::by_id(cmd) { c.run(s, tx); }
    });
}

/// WPS-style Home: high-end, full-bleed, three-column workspace.
/// Left navigation mirrors WPS's fixed entries; the centre holds search,
/// quick-create cards and recent documents; the right holds quick actions and
/// the shortcuts. All document types share the same window tab strip.
fn hub(s: &App, k: &Kit, top: Option<El>) -> El {
    let c = &k.c;
    let red = Color { r: 0.725, g: 0.231, b: 0.169, a: 1.0 };
    let red_soft = Color { r: 0.980, g: 0.925, b: 0.910, a: 1.0 };
    let blue = Color { r: 0.20, g: 0.45, b: 0.85, a: 1.0 };
    let green = Color { r: 0.16, g: 0.60, b: 0.38, a: 1.0 };
    let pdf_ink = Color { r: 0.85, g: 0.28, b: 0.24, a: 1.0 };
    let canvas = Color { r: 0.984, g: 0.988, b: 0.994, a: 1.0 };
    let white = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };

    // The hub's own width, as it was laid out last. The rail beside the files
    // needs room of its own; a narrow window gives that room to the files.
    // The window's size is the fallback, for the first frame, before the hub
    // has been laid out at all.
    let laid = rune::memo::layout_with("hub", |r: [f32; 4]| r[2]).unwrap_or(0.0);
    let width = if laid > 1.0 { laid } else { crate::boot::window_size().0 };
    let rail = width >= RAIL_MIN;

    let badge = |ch: &'static str, ink: Color, size: f32| {
        el().size(size, size).radius((size * 0.24) as f32).fill(ink.alpha(0.12)).center()
            .child(text(ch).font(rune::TextStyle::new(size * 0.46, 700.0)).color(ink))
    };

    let nav = |key: &'static str, label: &'static str, mark: Option<(&'static str, Color)>, id: Option<&'static str>, active: bool| {
        let mut e = row().key(format!("hub-nav-{key}")).gap(11.0).center_y()
            .px(14.0).py(9.5).radius(8.0).cursor(Cursor::Pointer);
        if active { e = e.fill(red_soft); }
        if let Some((ch, ink)) = mark {
            e = e.child(badge(ch, ink, 20.0));
        } else {
            e = e.child(el().w(20.0).h(20.0));
        }
        e = e.child(text(label).font(if active { rune::TextStyle::new(13.0, 650.0) } else { k.ty.ui })
            .color(if active { red } else { c.text_muted }));
        if active { e = e.child(el().grow(1.0)).child(el().size(4.0, 16.0).radius(2.0).fill(red)); }
        if let Some(id) = id {
            e = e.on_press(move |s: &mut App, tx: &mut Tx| {
                if let Some(cmd) = crate::commands::by_id(id) { cmd.run(s, tx); }
            });
        }
        e
    };

    let side = col().key("hub-side")
        .w(188.0).h_full().px(12.0).py(18.0).gap(12.0)
        .fill(white)
        .child(row().gap(10.0).center_y().px(10.0).pb(14.0)
            .child(el().size(30.0, 30.0).radius(9.0).fill(red).center()
                .child(text(t::hub_seal()).font(rune::TextStyle::new(16.0, 700.0)).color(Color::WHITE)))
            .child(col().gap(1.0)
                .child(text(brand::NAME).font(rune::TextStyle::new(14.0, 700.0)).color(c.text_strong))
                .child(text(t::hub_tagline()).font(k.ty.small).color(c.text_faint))))
        // WPS's left rail starts with the new-document button; it opens a menu,
        // because "new" means a document, a spreadsheet or a PDF, and the
        // button cannot be right every time.
        .child(el().key("hub-new").radius(9.0).fill(red).px(14.0).py(9.0).cursor(Cursor::Pointer)
            .on_press(|s: &mut App, tx: &mut Tx| new_menu(s, tx, "hub-new"))
            .child(row().gap(7.0).center_y()
                .child(rune::icon(&ic::PLUS, 14.0).color(Color::WHITE))
                .child(text(t::hub_new_document()).font(rune::TextStyle::new(13.0, 600.0)).color(Color::WHITE))))
        .child(col().gap(3.0)
            .child(nav("home", t::hub_home(), None, None, true))
            .child(nav("doc", t::hub_docs(), Some(("W", blue)), Some("office-new-doc"), false))
            .child(nav("sheet", t::hub_sheets(), Some(("X", green)), Some("office-new-sheet"), false))
            .child(nav("pdf", t::hub_pdfs(), Some(("P", pdf_ink)), Some("office-new-pdf"), false))
            .child(nav("open", t::hub_open_local(), None, None, false)
                .on_press(|_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx))))
        .child(el().grow(1.0))
        .child(col().gap(4.0).px(10.0)
            .child(el().h(1.0).fill(c.border_muted))
            .child(text(t::hub_note()).font(k.ty.small).color(c.text_faint).wrap()));

    let quick_card = |key: &'static str, ch: &'static str, ink: Color, title: &'static str, sub: &'static str, id: Option<&'static str>| {
        let mut e = col().key(key).gap(8.0).px(16.0).py(15.0)
            .radius(12.0).border(1.0, c.border_muted).fill(white).cursor(Cursor::Pointer)
            .child(badge(ch, ink, 32.0))
            .child(text(title).font(rune::TextStyle::new(13.5, 600.0)).color(c.text_strong))
            .child(text(sub).font(k.ty.small).color(c.text_faint));
        if let Some(id) = id {
            e = e.on_press(move |s: &mut App, tx: &mut Tx| {
                if let Some(cmd) = crate::commands::by_id(id) { cmd.run(s, tx); }
            });
        } else {
            e = e.on_press(|_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx));
        }
        e
    };

    let recent_rows: Vec<El> = s.recent.iter().take(12).enumerate().map(|(i, p)| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let (ch, ink) = match ext.as_str() {
            "xlsx" | "xls" | "csv" => ("X", green),
            "docx" | "doc" | "rtf" | "odt" => ("W", blue),
            _ => ("P", pdf_ink),
        };
        let dir = p.parent().and_then(|d| d.to_string_lossy().rsplit(['\\', '/']).next().map(|s| s.to_string())).unwrap_or_default();
        let when = std::fs::metadata(p).and_then(|m| m.modified()).ok()
            .and_then(|t| t.elapsed().ok())
            .map(|d| {
                let days = d.as_secs() / 86400;
                if days == 0 { t::hub_today().to_string() }
                else if days == 1 { t::hub_yesterday().to_string() }
                else if days < 30 { t::hub_days_ago(days) }
                else { t::hub_months_ago(days / 30) }
            })
            .unwrap_or_default();
        let open = p.clone();
        // A PDF shows its first page; a Word file or a spreadsheet has none to
        // show, and says what it is with its badge instead.
        let mark: El = match s.recents.thumb(p) {
            Some(px) => el().size(26.0, 34.0).radius(3.0).fill(Color::WHITE)
                .clip_rounded(3.0).border(1.0, c.border_muted)
                .child(el().size(26.0, 34.0).pixels_fit(px, SurfaceFit::Fill)),
            None => badge(ch, ink, 26.0),
        };
        row().key(format!("hub-recent-{i}")).gap(12.0).center_y()
            .px(12.0).py(8.0).radius(8.0).cursor(Cursor::Pointer)
            .on_press(move |s: &mut App, _tx: &mut Tx| s.open_path(open.clone()))
            .child(mark)
            .child(text(name).font(rune::TextStyle::new(13.0, 550.0)).color(c.text_base).truncate_middle().grow(1.0))
            .child(text(dir).font(k.ty.small).color(c.text_faint).truncate_middle())
            .child(text(when).font(k.ty.small).color(c.text_faint))
    }).collect();

    // The search: what the person is looking for, among the files they have
    // opened. It filters the list below it as they type.
    let query = s.start.query.text.trim().to_lowercase();
    let searching = !query.is_empty();
    let empty = s.recent.is_empty();
    let shown: Vec<El> = if query.is_empty() {
        recent_rows
    } else {
        s.recent.iter().take(12).enumerate()
            .filter(|(_, p)| {
                p.file_name().map(|n| n.to_string_lossy().to_lowercase().contains(&query))
                    .unwrap_or(false)
            })
            .filter_map(|(i, _)| recent_rows.get(i).cloned())
            .collect()
    };
    let no_match = searching && shown.is_empty() && !empty;

    let centre = col().key("hub-main").grow(1.0).min_w(0.0).h_full().px(30.0).py(22.0)
        .children(top)
        .child(row().gap(12.0).center_y()
            .child(rune::text_input(&s.start.query, k.ty.ui)
                .key("hub-search")
                .single_line()
                .label(t::hub_search().to_string())
                .placeholder(t::hub_search().to_string(), c.text_faint)
                // A fixed width, not a growing one: a field that grows with the
                // window takes the column beside it off the window with it.
                .w(420.0)
                .px(12.0).py(8.0)
                .radius(9.0)
                .fill(white)
                .border(1.0, c.border_muted)
                .color(c.text_base)
                .caret(c.text_base, k.selection())
                .on_edit(|s: &mut App| &mut s.start.query))
            .child(el().key("hub-new-main").radius(9.0).fill(red).px(18.0).py(9.0).cursor(Cursor::Pointer)
                .on_press(|s: &mut App, tx: &mut Tx| new_menu(s, tx, "hub-new-main"))
                .child(text(t::hub_new()).font(rune::TextStyle::new(13.0, 600.0)).color(Color::WHITE)))
            .child(el().radius(9.0).border(1.0, c.border_muted).fill(white).px(18.0).py(9.0)
                .cursor(Cursor::Pointer)
                .on_press(|_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx))
                .child(text(t::hub_open()).font(rune::TextStyle::new(13.0, 600.0)).color(c.text_base))))
        .child(el().h(24.0))
        .child(row().gap(12.0)
            .child(quick_card("hub-card-doc", "W", blue, t::hub_new_word(), t::hub_new_word_about(), Some("office-new-doc")))
            .child(quick_card("hub-card-sheet", "X", green, t::hub_new_sheet(), t::hub_new_sheet_about(), Some("office-new-sheet")))
            .child(quick_card("hub-card-pdf", "P", pdf_ink, t::hub_new_pdf(), t::hub_new_pdf_about(), Some("office-new-pdf"))))
        .child(el().h(26.0))
        .child(row().justify_between().center_y().pb(10.0)
            .child(text(if searching { t::hub_results() } else { t::hub_recent() })
                .font(rune::TextStyle::new(15.0, 700.0)).color(c.text_strong))
            .child(text(t::hub_open_link()).font(k.ty.small).color(c.text_muted).cursor(Cursor::Pointer)
                .on_press(|_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx))))
        .child(el().h(1.0).fill(c.border_muted))
        .child(col().gap(2.0).children(shown)
            .children(empty.then(|| col().px(12.0).py(26.0)
                .child(text(t::hub_no_recent()).font(rune::TextStyle::new(13.5, 600.0)).color(c.text_muted))
                .child(text(t::hub_no_recent_about()).font(k.ty.small).color(c.text_faint).pt(6.0))))
            .children(no_match.then(|| col().px(12.0).py(26.0)
                .child(text(t::hub_no_match()).font(rune::TextStyle::new(13.5, 600.0)).color(c.text_muted))
                .child(text(t::hub_no_match_about()).font(k.ty.small).color(c.text_faint).pt(6.0)))))
        .child(el().grow(1.0));

    // The rail beside the files: what can be done at once, and the keys that
    // do it. It is the one column that gives way when the window is narrow.
    let action = |key: &'static str, icn: &'static rune::Icon, label: &'static str, run: fn(&mut App, &mut Tx)| {
        row().key(key).gap(10.0).center_y().px(8.0).py(7.0).radius(7.0).cursor(Cursor::Pointer)
            .child(rune::icon(icn, 15.0).color(c.icon_muted))
            .child(text(label).font(rune::TextStyle::new(12.5, 550.0)).color(c.text_base).grow(1.0))
            .on_press(move |s: &mut App, tx: &mut Tx| run(s, tx))
    };
    let shortcut = |key: &'static str, what: &'static str| {
        row().gap(8.0).center_y()
            .child(el().radius(5.0).fill(c.layer_01).px(6.0).py(2.0)
                .child(text(key).font(rune::TextStyle::new(10.5, 600.0)).color(c.text_muted)))
            .child(text(what).font(k.ty.small).color(c.text_faint).grow(1.0).wrap())
    };
    let right = col().key("hub-right").w(RAIL_W).min_w(0.0).h_full().px(14.0).py(22.0).gap(10.0)
        .child(text(t::hub_actions()).font(rune::TextStyle::new(12.5, 700.0)).color(c.text_strong))
        .child(col().gap(2.0).radius(12.0).border(1.0, c.border_muted).fill(white).px(6.0).py(6.0)
            .child(action("hub-act-open", &ic::OPEN_FILE, t::hub_action_open(),
                |_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx)))
            .child(action("hub-act-merge", &ic::COPY, t::hub_action_merge(),
                |s: &mut App, tx: &mut Tx| {
                    if let Some(cmd) = crate::commands::by_id("merge-pdfs") { cmd.run(s, tx); }
                }))
            .child(action("hub-act-new-pdf", &ic::FILE_DOCUMENT, t::hub_action_new_pdf(),
                |s: &mut App, tx: &mut Tx| {
                    if let Some(cmd) = crate::commands::by_id("office-new-pdf") { cmd.run(s, tx); }
                })))
        .child(text(t::hub_shortcuts()).font(rune::TextStyle::new(12.5, 700.0)).color(c.text_strong).pt(8.0))
        .child(col().gap(7.0).radius(12.0).border(1.0, c.border_muted).fill(white).px(12.0).py(11.0)
            .child(shortcut("Ctrl + N", t::hub_shortcut_new()))
            .child(shortcut("Ctrl + O", t::hub_shortcut_open()))
            .child(shortcut("Ctrl + Tab", t::hub_shortcut_tabs()))
            .child(shortcut("Ctrl + S", t::hub_shortcut_save())))
        .child(el().grow(1.0))
        .child(text(format!("{} · {}", brand::NAME, t::hub_foot())).font(k.ty.small).color(c.text_faint).wrap());

    row().key("hub").w_full().h_full().fill(canvas)
        .child(side).child(el().w(1.0).h_full().fill(c.border_muted))
        .child(centre)
        // The notes beside the files need room of their own; a narrow window
        // gives it to the files instead.
        .children(rail.then_some(right))
}

// ---- The stroke and the wordmark ----

/// The stroke's height for its width: icon-mono.svg's path spans 272 × 39 of its own units.
const STROKE_ASPECT: f32 = 39.0 / 272.0;
/// The wordmark's (about.rs): 1639 × 719.
const MAKER_ASPECT: f32 = 719.0 / 1639.0;

/// The brand wordmark as a quiet watermark: the product's own name, not any upstream artwork.
fn stroke(k: &Kit, dark: bool, w: f32) -> El {
    let h = (w * STROKE_ASPECT).ceil();
    let size = (h * 0.9).min(56.0);
    el().key("stroke").h(h).w(w).items_center().justify_center().a11y_hidden()
        .child(text(brand::NAME).font(rune::TextStyle::new(size, 700.0)).color(k.c.text_base.alpha(if dark { 0.10 } else { 0.12 })))
}

/// The maker's wordmark, as About's foot has it: dimmed until the pointer's on it; it links to the maker.
fn wordmark(s: &App, k: &Kit, dark: bool) -> El {
    let alpha = if s.start.maker_hover { 0.5 } else if dark { 0.2 } else { 0.26 };
    el().key("maker")
        .size(MAKER_W, (MAKER_W * MAKER_ASPECT).ceil())
        .role("link")
        .label(brand::MAKER)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(2.0, 3.0, k.c.border_focus)
        .radius(k.radius.sm)
        .on_hover_change(|s: &mut App, on: bool, _: &mut Tx| s.start.maker_hover = on)
        .on_press(|_: &mut App, tx: &mut Tx| {
            let _ = tx.open_url(brand::MAKER_URL);
        })
        .child(text(brand::NAME).font(rune::TextStyle::new(15.0, 600.0)).color(k.c.text_base.alpha(alpha)).a11y_hidden())
}

// ---- No recent files ----

/// The drop card, and the actions under it.
fn fresh(s: &App, k: &Kit, w: f32, dark: bool) -> El {
    let c = &k.c;
    let card = col()
        .key("drop")
        .size(DROP[0].min(w - 2.0 * SIDE), DROP[1])
        .center()
        .px(SIDE)
        .radius(12.0)
        .border(1.0, if s.drop_hover { c.border_focus } else { c.border_base })
        .border_dash(5.0, 4.0)
        .hover_fill(c.hover)
        .cursor(Cursor::Pointer)
        .focusable(false)
        .on_press(|_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx))
        .child(sheets(k, dark))
        .child(el().h(16.0))
        .child(text(t::open_a_pdf()).font(TITLE).color(c.text_base))
        .child(el().h(4.0))
        .child(text(t::start_drop_hint_media(crate::keymap::label("open"))).font(k.ty.ui).color(c.text_muted).wrap().align(rune::Align::Center));
    col().items_center().child(card).child(el().h(24.0)).child(actions(s, k, w))
}

/// Two sheets of paper, one behind the other.
fn sheets(k: &Kit, dark: bool) -> El {
    let line = |w: f32, y: f32, ink: Color| el().absolute(8.0, y).size(w, 2.0).radius(1.0).fill(ink);
    let grey = Color::BLACK.alpha(0.12);
    let back = el().absolute(0.0, 8.0).size(40.0, 52.0).radius(3.0).fill(if dark { Color::WHITE.alpha(0.28) } else { Color::BLACK.alpha(0.14) }).rotate(-0.12);
    let front = k.elevate(
        el().absolute(22.0, 0.0)
            .size(46.0, 60.0)
            .radius(3.0)
            .fill(Color::WHITE)
            .child(el().absolute(8.0, 10.0).size(22.0, 3.0).radius(1.5).fill(Color::BLACK.alpha(0.7)))
            .child(line(30.0, 19.0, grey))
            .child(line(30.0, 25.0, grey))
            .child(line(22.0, 31.0, grey)),
        &k.elevation.raised,
    );
    el().key("sheets").size(70.0, 64.0).a11y_hidden().child(back).child(front)
}

// ---- Recent files ----

/// How many of `n` recent files' cards fit `w` beside the drop tile.
fn fit(w: f32, n: usize) -> usize {
    let room = w - 2.0 * SIDE + SHELF_GAP;
    (((room / (SHELF[0] + SHELF_GAP)).floor() as usize).saturating_sub(1)).min(n)
}

/// The recent files' first pages and the drop tile, over the actions; `None` where not even one
/// card fits beside the tile (a narrow pane), for `rows`.
fn shelf(s: &App, k: &Kit, w: f32, dark: bool) -> Option<El> {
    let c = &k.c;
    let one = s.recent.len() == 1;
    let size = if one { ONE } else { SHELF };
    let n = if one { usize::from(2.0 * ONE[0] + SHELF_GAP + 2.0 * SIDE <= w) } else { fit(w, s.recent.len()) };
    if n == 0 {
        return None;
    }
    let cards = s.recent.iter().take(n).enumerate().map(|(i, p)| card(s, k, i, p, size, dark));
    let shelf = row()
        .key("recent")
        .role("list")
        .label(t::recent())
        .gap(SHELF_GAP)
        // Arrows move between the cards as laid out; Tab still visits each.
        .directional_focus()
        .children(cards)
        .child(tile(s, k, size));
    let more = s.recent.len() - n;
    Some(
        col()
            .items_center()
            .child(
                col()
                    .child(text(t::recent()).font(k.ty.small_medium).color(c.text_faint).pb(8.0))
                    .child(shelf),
            )
            .children((more > 0).then(|| text(t::start_more_recent(more as u64)).font(k.ty.small).color(c.text_faint).pt(14.0)))
            .child(el().h(if one { 32.0 } else { 28.0 }))
            .child(actions(s, k, w)),
    )
}

/// A recent file: its first page (plain paper until its thumbnail comes), its name cut in the
/// middle, its folder and pages. A press or Return opens it.
fn card(s: &App, k: &Kit, i: usize, path: &Path, size: [f32; 2], dark: bool) -> El {
    let c = &k.c;
    // The name without its .pdf, as the page itself says what it is.
    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().and_then(|d| d.file_name()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let pages = s.recents.meta.get(path).and_then(|m| m.pages);
    let detail = match pages {
        Some(n) => t::start_recent_detail(&folder, n),
        None => folder.clone(),
    };
    let heard = match pages {
        Some(n) => format!("{folder}, {}", t::start_recent_pages(n as u64)),
        None => folder,
    };
    // White in both appearances, as the pages are; in light a hairline over the page's edge (a
    // border of its own would be under the thumbnail), where white meets the white frame.
    let edge = (!dark).then(|| el().absolute(0.0, 0.0).size(size[0], size[1]).radius(4.0).border(1.0, Color::BLACK.alpha(0.12)));
    let paper = el()
        .key("paper")
        .size(size[0], size[1])
        .radius(4.0)
        .fill(Color::WHITE)
        .clip_rounded(4.0)
        .children(s.recents.thumb(path).map(|px| el().size(size[0], size[1]).pixels_fit(px, SurfaceFit::Fill)))
        .children(edge);
    let open = path.to_path_buf();
    col()
        .key(format!("recent-{i}"))
        .w(size[0])
        .role("button")
        .label(name.clone())
        .description(heard)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .tab_always(true)
        .press_on_return()
        .focus_ring(2.0, 4.0, c.border_focus)
        .radius(6.0)
        .on_press(move |s: &mut App| s.open_path(open.clone()))
        .child(k.elevate(paper, &k.elevation.raised))
        .child(text(name).font(k.ty.small_medium).color(c.text_base).truncate_middle().max_w(size[0]).pt(10.0).a11y_hidden())
        .child(text(detail).font(k.ty.small).color(c.text_faint).truncate_middle().max_w(size[0]).pt(2.0).a11y_hidden())
}

/// Where more PDFs go: a dashed tile beside the cards; a press opens the file dialog.
fn tile(s: &App, k: &Kit, size: [f32; 2]) -> El {
    let c = &k.c;
    let inner = col()
        .size(size[0], size[1])
        .center()
        .gap(8.0)
        .px(12.0)
        .radius(6.0)
        .border(1.0, if s.drop_hover { c.border_focus } else { c.border_base })
        .border_dash(4.0, 3.0)
        .hover_fill(c.hover)
        .child(icon(&ic::DOWNLOAD, 16.0).color(c.icon_muted))
        .child(text(t::start_drop_pdfs()).font(k.ty.small).color(c.text_muted).wrap().align(rune::Align::Center).max_w(size[0] - 24.0));
    col()
        .key("drop-tile")
        .w(size[0])
        .cursor(Cursor::Pointer)
        .focusable(false)
        .on_press(|_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx))
        .child(inner)
        .child(text(t::start_open_another()).font(k.ty.small_medium).color(c.text_muted).truncate().max_w(size[0]).pt(10.0))
        .child(text(t::start_or_press(crate::keymap::label("open"))).font(k.ty.small).color(c.text_faint).truncate().max_w(size[0]).pt(2.0))
}

/// Where no card fits (a narrow pane): the recent files as rows, under Open…, as before the cards.
fn rows(s: &App, k: &Kit, w: f32) -> El {
    let c = &k.c;
    let rows = s.recent.iter().enumerate().map(|(i, path)| {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = path.parent().and_then(|d| d.file_name()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let open = path.clone();
        SidebarRow::new(name).icon(&ic::FILE_DOCUMENT).detail(dir).on_select(move |s: &mut App, _tx: &mut Tx| s.open_path(open.clone())).build(k).key(format!("recent-{i}"))
    });
    col()
        .items_center()
        .child(actions(s, k, w))
        .child(el().h(28.0))
        .child(col().key("recent").role("list").label(t::recent()).w_full().max_w(360.0).child(text(t::recent()).font(k.ty.small_medium).color(c.text_faint).px(8.0).pb(4.0)).children(rows))
}

// ---- The actions ----

/// Open…, Scan… (where the build scans), New blank, Merge PDFs…, and with no recent files Try the sample: on as
/// few lines as `w` allows.
fn actions(s: &App, k: &Kit, w: f32) -> El {
    let lines = layout_actions(s, k, w).into_iter().map(|line| row().gap(8.0).center_y().children(line.into_iter().map(|a| action(k, a))));
    col().key("actions").items_center().gap(8.0).children(lines)
}

#[derive(Clone, Copy)]
enum Action {
    Open,
    Scan,
    Blank,
    Merge,
    Sample,
}

fn label(a: Action) -> &'static str {
    match a {
        Action::Open => t::open(),
        Action::Scan => t::start_scan(),
        Action::Blank => t::start_new_blank(),
        Action::Merge => t::merge_pdfs(),
        Action::Sample => t::start_try_sample(),
    }
}

fn wanted(s: &App) -> Vec<Action> {
    let mut all = vec![Action::Open];
    if cfg!(feature = "scanner") {
        all.push(Action::Scan);
    }
    all.push(Action::Blank);
    all.push(Action::Merge);
    if s.recent.is_empty() {
        all.push(Action::Sample);
    }
    all
}

/// The actions in lines that fit `w`, each as wide as its words, its icon and its padding.
fn layout_actions(s: &App, k: &Kit, w: f32) -> Vec<Vec<Action>> {
    let room = w - 2.0 * SIDE;
    let mut lines: Vec<Vec<Action>> = Vec::new();
    let mut used = 0.0;
    for a in wanted(s) {
        let width = rune::text::measure(label(a), &[], k.ty.ui, None).0 + 48.0;
        match lines.last_mut() {
            Some(line) if used + 8.0 + width <= room => {
                line.push(a);
                used += 8.0 + width;
            }
            _ => {
                lines.push(vec![a]);
                used = width;
            }
        }
    }
    lines
}

fn action(k: &Kit, a: Action) -> El {
    let (key, b) = match a {
        Action::Open => ("open", Button::new(label(a)).variant(ButtonVariant::Submit).icon(&ic::FOLDER).on_press(|_: &mut App, tx: &mut Tx| crate::commands::open_dialog(tx))),
        Action::Scan => ("scan", Button::new(label(a)).icon(&crate::tools::SCANNER).on_press(crate::scan::new_document)),
        Action::Blank => ("new-blank", Button::new(label(a)).icon(&crate::tools::BLANK_PAGE).on_press(|s: &mut App| new_blank(s))),
        Action::Merge => ("merge-pdfs", Button::new(label(a)).icon(&crate::tools::SPLIT_PAGES).on_press(|s: &mut App, tx: &mut Tx| crate::edit::split_merge::open_merge(s, tx))),
        Action::Sample => ("sample", Button::new(label(a)).variant(ButtonVariant::GhostMuted).icon(&ic::FILE_DOCUMENT).on_press(|s: &mut App| open_sample(s))),
    };
    b.build(k).key(key)
}

/// New blank: one blank page, A4 or Letter as the person's region uses, in an untitled tab, as a
/// document made from images is (`edit::image_pages::new_document`).
pub fn new_blank(s: &mut App) {
    let made = reader_ops::edit::new_blank(1, paper()).and_then(|d| d.to_bytes(&reader_ops::edit::SaveOptions::default())).map_err(|e| e.to_string()).and_then(|b| untitled_file(s, b));
    let path = match made {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("can't make a blank document: {e}");
            s.edit.error = Some(t::cant_open(t::untitled()));
            return;
        }
    };
    let n = s.tabs.iter().filter(|t| t.edit.untitled).count();
    s.open_path(path);
    if let Some(tab) = s.tab_mut() {
        tab.edit.untitled = true;
        tab.title = if n == 0 { t::untitled().into() } else { t::untitled_n(n + 1) };
    }
}

/// An untitled document's file: under the cache until it's saved, or held by the page in the browser.
fn untitled_file(s: &App, bytes: Vec<u8>) -> Result<PathBuf, String> {
    #[cfg(feature = "fs")]
    {
        let dir = s.dirs.as_ref().map(|d| d.cache().to_path_buf()).unwrap_or_else(std::env::temp_dir).join("untitled");
        // The cache's untitled documents are this user's only.
        reader_core::private::dir(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{}-blank-{}.pdf", std::process::id(), s.next_id));
        reader_core::private::write(&path, &bytes).map_err(|e| e.to_string())?;
        Ok(path)
    }
    #[cfg(not(feature = "fs"))]
    {
        let _ = s;
        Ok(crate::files::hold(&format!("{}.pdf", t::untitled()), bytes))
    }
}

/// US Letter where it's the paper sold (most of the Americas, the Philippines), A4 elsewhere, by
/// the region of the person's first language.
fn paper() -> [f64; 2] {
    let langs = reader_i18n::system_languages();
    let region = langs.first().and_then(|tag| tag.split(['-', '_']).skip(1).find(|p| p.len() == 2)).map(|r| r.to_ascii_uppercase());
    match region.as_deref() {
        Some("US" | "CA" | "MX" | "PH" | "CL" | "CO" | "VE" | "GT" | "CR" | "PA" | "PR" | "DO" | "SV" | "NI") => [612.0, 792.0],
        _ => [595.0, 842.0],
    }
}

/// Try the sample: the phones' two-page sample, copied once into the app's data where it stays
/// as left (as the phones keep theirs), and opened; in the browser, held by the page.
pub fn open_sample(s: &mut App) {
    #[cfg(feature = "fs")]
    let path = {
        let dir = s.dirs.as_ref().map(|d| d.data().to_path_buf()).unwrap_or_else(std::env::temp_dir).join("sample");
        let path = dir.join(SAMPLE_NAME);
        if !path.exists() && let Err(e) = reader_core::private::dir(&dir).and_then(|_| reader_core::private::write(&path, SAMPLE)) {
            tracing::warn!("can't copy the sample to {}: {e}", path.display());
            s.edit.error = Some(t::cant_open(SAMPLE_NAME));
            return;
        }
        path
    };
    #[cfg(not(feature = "fs"))]
    let path = crate::files::hold(SAMPLE_NAME, SAMPLE.to_vec());
    s.open_path(path);
}
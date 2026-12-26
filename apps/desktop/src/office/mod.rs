//! Unified WPS-style Office tabs embedded into the main Rune window.
//!
//! Word and Excel editors are ONLYOFFICE's offline static bundle (AGPLv3),
//! served from 127.0.0.1 and hosted by WebView2 as a child of a
//! `rune::NativeView` slot in the main window's tab body. PDF tabs keep Rune's
//! native canvas. All file types share one window, one tab strip, and one
//! "Home" screen; switching tabs preserves each editor's live state.

mod bundle;
mod http;
mod sandbox;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use base64::Engine;
use rune::{Color, NativeView, Tx};
use wry::{WebView, WebViewBuilder, WebContext, http::Request};
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GW_CHILD, GetClientRect, GetParent, GetWindow, SetWindowLongPtrW, SetWindowPos,
    GWLP_WNDPROC, SWP_NOACTIVATE, SWP_NOZORDER, WM_ERASEBKGND, WM_SIZE, WM_WINDOWPOSCHANGED,
};
use windows::core::PCWSTR;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    Common::COMDLG_FILTERSPEC, FileOpenDialog, FileSaveDialog, FOS_FILEMUSTEXIST,
    FOS_OVERWRITEPROMPT, IFileOpenDialog, IFileSaveDialog, IShellItem, SIGDN_FILESYSPATH,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Doc,
    Sheet,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self { Kind::Doc => "文档", Kind::Sheet => "表格" }
    }
    pub fn badge(self) -> &'static str {
        match self { Kind::Doc => "W", Kind::Sheet => "X" }
    }
    fn ext(self) -> &'static str {
        match self { Kind::Doc => "docx", Kind::Sheet => "xlsx" }
    }
    fn blank(self) -> &'static str {
        match self { Kind::Doc => "blank/blank.docx", Kind::Sheet => "blank/blank.xlsx" }
    }
    fn filter(self) -> (&'static str, &'static str) {
        match self {
            Kind::Doc => ("Word 文档 (*.docx;*.doc)", "*.docx;*.doc;*.rtf;*.odt;*.txt"),
            Kind::Sheet => ("Excel 表格 (*.xlsx;*.xls;*.csv)", "*.xlsx;*.xls;*.csv;*.ods"),
        }
    }

    /// The editor a file belongs in, by its extension.
    ///
    /// This is the routing the whole product turns on: a `.docx` opens in the
    /// Word editor, a `.xlsx` in the spreadsheet editor, and everything else
    /// stays with the PDF reader. Without it every file, whatever it is, was
    /// handed to the PDF reader, which of course could not read it.
    pub fn for_path(path: &Path) -> Option<Kind> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "xls" | "xlsx" | "xlsm" | "xlt" | "xltx" | "xltm" | "ods" | "fods" | "csv" => {
                Some(Kind::Sheet)
            }
            "doc" | "docx" | "docm" | "dot" | "dotx" | "dotm" | "rtf" | "odt" | "fodt" | "txt" => {
                Some(Kind::Doc)
            }
            _ => None,
        }
    }
}

/// State attached to an Office tab in `Tab::office`.
pub struct TabOffice {
    pub kind: Kind,
    pub slot: NativeView,
    pub embedded: bool,
    /// The WebView2 child has painted its own host page; until then the pale
    /// "preparing" view stays over the slot so a dark child window never flashes.
    pub ready: bool,
    pub title: String,
    /// How often embedding this tab has been tried and failed; a tab that
    /// cannot be embedded is left alone instead of retried forever.
    pub attempts: u8,
    /// The browser child is being created for this tab right now.
    ///
    /// Creating it pumps the window's messages, and a message that comes back
    /// runs this poll again. Without this flag the second pass would see the
    /// tab as still not embedded and start the whole thing over, over and over,
    /// and the window would never come back.
    pub embedding: bool,
    /// Embedding gave up: the tab stays as it is instead of being retried on
    /// every pass for the rest of the session.
    pub abandoned: bool,
}
static READY_TABS: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
struct Embedded {
    webview: Rc<WebView>,
    state: Rc<RefCell<OfficeState>>,
    /// The `RuneNativeViewContainer` HWND this view was hooked onto.
    container: isize,
}

/// The shared pieces every Office tab needs, built once and reused.
///
/// Opening a tab used to make a fresh HTTP server (a fresh port, a fresh thread)
/// and a fresh `WebContext`. A `WebContext` is a whole WebView2 browser
/// environment: making a new one per tab starts another browser process and
/// throws away the disk cache, so every tab paid for a cold Chromium start.
/// Both are shared now, so a second tab is a second view onto a browser that is
/// already running with its cache warm.
struct Shared {
    /// Serves the ONLYOFFICE bundle on the loopback. One server, one port.
    server: http::Server,
    /// The WebView2 environment the tabs' views live in.
    context: Rc<RefCell<WebContext>>,
    /// The browser environment itself, once the first editor has made one.
    ///
    /// WebView2 allows one environment per user data folder: a second request
    /// for the same folder never answers, and the editor that asked for it
    /// waits for ever. The first tab's environment is therefore kept and handed
    /// to every later tab, so a second editor is a second view onto the
    /// browser that is already running.
    environment: Rc<RefCell<Option<ICoreWebView2Environment>>>,
}

thread_local! {
    static SHARED: RefCell<Option<Rc<Shared>>> = const { RefCell::new(None) };
}

/// The shared server and browser environment, made on first use.
fn shared() -> Option<Rc<Shared>> {
    SHARED.with(|cell| {
        if let Some(s) = cell.borrow().as_ref() { return Some(s.clone()); }
        let root = office_root()?;
        let server = http::serve(root)?;
        let data_dir = std::env::var_os("JIANJI_OFFICE_WEBVIEW2_DATA")
            .map(PathBuf::from)
            // Beside the bundle, not in the temporary folder: the browser's disk
            // cache is what makes a new editor open at once, and the temporary
            // folder is emptied now and then, which threw that cache away.
            .or_else(|| bundle::cache_dir().map(|c| c.join("webview2-data")))
            .unwrap_or_else(|| std::env::temp_dir().join("jianji-office-webview2"));
        let context = WebContext::new(Some(data_dir));
        let shared = Rc::new(Shared {
            server,
            context: Rc::new(RefCell::new(context)),
            environment: Rc::new(RefCell::new(None)),
        });
        *cell.borrow_mut() = Some(shared.clone());
        Some(shared)
    })
}

struct OfficeState {
    pending_save: Option<PathBuf>,
    current_name: String,
}

enum Cmd {
    New(Kind),
    Close(u64),
    Open(u64, Kind),
    SaveAs(u64, Kind),
}

thread_local! {
    static ORIG_PROCS: RefCell<HashMap<isize, isize>> = RefCell::new(HashMap::new());
    static RESIZE_WEBVIEWS: RefCell<HashMap<isize, Rc<WebView>>> = RefCell::new(HashMap::new());
    static WEBVIEWS: RefCell<HashMap<u64, Embedded>> = RefCell::new(HashMap::new());
    static CMD_TX: RefCell<Option<Sender<Cmd>>> = const { RefCell::new(None) };
    static CMD_RX: RefCell<Option<Receiver<Cmd>>> = const { RefCell::new(None) };
}

fn ensure_channel() {
    CMD_TX.with(|c| {
        if c.borrow().is_none() {
            let (tx, rx) = mpsc::channel();
            *c.borrow_mut() = Some(tx);
            CMD_RX.with(|r| *r.borrow_mut() = Some(rx));
        }
    });
}

fn emit(cmd: Cmd) {
    CMD_TX.with(|c| {
        if let Some(tx) = c.borrow().as_ref() { let _ = tx.send(cmd); }
    });
}

fn diag(msg: &str) {
    use std::io::Write;
    if std::env::var_os("JIANJI_OFFICE_DIAG").is_none() { return; }
    let path = std::env::temp_dir().join("jianji-office-diag.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", msg);
    }
}

/// Use a bundled fixed-version WebView2 runtime when present, so the editors work
/// even if the system evergreen runtime is damaged or not installed.
fn set_fixed_env(dir: &Path) {
    unsafe extern "system" {
        fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    }
    let name: Vec<u16> = "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER\0".encode_utf16().collect();
    let native = dir.to_string_lossy().replace('/', "\\");
    let value: Vec<u16> = native.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { SetEnvironmentVariableW(name.as_ptr(), value.as_ptr()); }
    diag(&format!("fixed webview2 runtime: {}", dir.display()));
}

pub fn prepare() {
    let candidates = [
        std::env::var_os("JIANJI_WEBVIEW2_DIR").map(PathBuf::from),
        std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("webview2"))),
    ];
    for dir in candidates.into_iter().flatten() {
        if dir.join("msedgewebview2.exe").exists() {
            set_fixed_env(&dir);
            break;
        }
    }
    // The bundle is unpacked beside the window, not on its thread: reading and
    // writing about 1.4 GB froze the window for minutes on the first launch.
    bundle::prewarm();
    // A bundle that was unpacked before the editor's service worker was known
    // to be missing still needs it, and the Word editor waits for its document
    // for ever without it.
    if let Some((office, _)) = bundle::ready() {
        bundle::ensure_service_worker(&office);
    }
}

/// Points WebView2 at the fixed runtime inside the bundle, once it is unpacked.
///
/// The runtime lives in the app's cache folder, not beside the executable, so
/// the installed app only learns its path after the background unpack is done.
/// Until then the browser would fall back to the system's evergreen runtime,
/// and the editors would look and behave differently on different machines.
fn fix_runtime() {
    thread_local! {
        static FIXED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if FIXED.with(|c| c.get()) { return; }
    let Some((_, webview)) = bundle::ready() else { return };
    if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_none() {
        set_fixed_env(&webview);
    }
    FIXED.with(|c| c.set(true));
}

fn office_root() -> Option<PathBuf> {
    // Resolved once. The bundle is unpacked on first use, which reads and writes
    // about 1.4 GB: doing that on the UI thread froze the window for minutes, and
    // repeating the lookup for every tab paid for it again. A bundle that is
    // not out yet is looked for again later, not remembered as missing.
    thread_local! {
        static ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
        static HITS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    ROOT.with(|cell| {
        if let Some(p) = cell.borrow().as_ref() { return Some(p.clone()); }
        let found = resolve_office_root();
        let n = HITS.with(|h| { let v = h.get() + 1; h.set(v); v });
        if n % 20 == 1 {
            diag(&format!("office_root resolve -> {:?}", found.as_ref().map(|p| p.display().to_string())));
        }
        if found.is_some() { *cell.borrow_mut() = found.clone(); }
        found
    })
}

/// Where the ONLYOFFICE bundle lives, once it is unpacked.
fn resolve_office_root() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("JIANJI_OFFICE_WEB") {
        let path = PathBuf::from(p);
        if path.join("onlyoffice.html").exists() { return Some(path); }
    }
    if let Some((office, _)) = bundle::beside(&std::env::current_exe().ok()?.parent()?) {
        return Some(office);
    }
    // The bundle is unpacked in the background. Waiting for it here would hold
    // the window still for minutes, so until it is out there is simply no
    // editor, and the tab says so while the work goes on.
    bundle::ready().map(|(office, _)| office)
}

fn save_dir() -> Option<PathBuf> {
    // When the app lives on another drive its cache is beside the executable;
    // keep newly created documents there too instead of growing the C: drive.
    if let (Ok(exe), Some(cache)) = (std::env::current_exe(), bundle::cache_dir())
        && let Some(parent) = exe.parent()
    {
        let app_data = parent.join(format!("{} Data", crate::brand::NAME));
        if cache.starts_with(&app_data) {
            let docs = app_data.join("documents");
            if fs::create_dir_all(&docs).is_ok() { return Some(docs); }
        }
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let dir = PathBuf::from(home).join("Documents").join("简极Office");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn shell_path(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(name.as_wide())))
    }
}

fn pick_open(kind: Kind) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let (label, spec) = kind.filter();
        let name = wstr(label);
        let spec_w = wstr(spec);
        let filters = [COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec_w.as_ptr()) }];
        dlg.SetFileTypes(&filters).ok()?;
        let title = wstr(match kind { Kind::Doc => "打开文档", Kind::Sheet => "打开表格" });
        dlg.SetTitle(PCWSTR(title.as_ptr())).ok()?;
        let flags = dlg.GetOptions().ok()? | FOS_FILEMUSTEXIST;
        dlg.SetOptions(flags).ok()?;
        dlg.Show(None).ok()?;
        shell_path(&dlg.GetResult().ok()?)
    }
}

fn pick_save(kind: Kind, suggested: &str) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let (label, spec) = kind.filter();
        let name = wstr(label);
        let spec_w = wstr(spec);
        let filters = [COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec_w.as_ptr()) }];
        dlg.SetFileTypes(&filters).ok()?;
        let title = wstr("另存为");
        dlg.SetTitle(PCWSTR(title.as_ptr())).ok()?;
        let flags = dlg.GetOptions().ok()? | FOS_OVERWRITEPROMPT;
        dlg.SetOptions(flags).ok()?;
        let file = wstr(suggested);
        dlg.SetFileName(PCWSTR(file.as_ptr())).ok()?;
        dlg.Show(None).ok()?;
        shell_path(&dlg.GetResult().ok()?)
    }
}

fn save_stream(kind: Kind, raw: &str, state: &OfficeState) -> Result<PathBuf, String> {
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let b64 = v.get("bufferB64").and_then(|x| x.as_str()).unwrap_or("");
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
    // Never overwrite a user's file with an empty or truncated stream.
    if bytes.len() < 64 { return Err("保存流为空或过小".into()); }
    let target = if let Some(p) = &state.pending_save {
        p.clone()
    } else {
        let name = v.get("fileName").and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| state.current_name.clone());
        let name = Path::new(&name).file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("未命名{}.{}", kind.label(), kind.ext()));
        save_dir().unwrap_or_default().join(name)
    };
    let ext = target.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
    let zipped = matches!(ext.as_str(),
        "docx" | "xlsx" | "docm" | "xlsm" | "dotx" | "dotm" | "xltx" | "xltm" | "odt" | "ods");
    if zipped && !bytes.starts_with(b"PK\x03\x04") {
        return Err("保存流不是有效的 Office 文档".into());
    }
    if let Some(parent) = target.parent() { fs::create_dir_all(parent).ok(); }
    if fs::read(&target).ok().as_deref() != Some(bytes.as_slice()) {
        fs::write(&target, bytes).map_err(|e| e.to_string())?;
    }
    Ok(target)
}

/// Put a document's bytes where the loopback server can serve them, and return
/// its URL. ONLYOFFICE's built-in file loader over HTTP is far more reliable
/// than its `openDocumentFromBinary` path (which failed with -82 on valid OOXML).
fn stage_doc(root: &Path, port: u16, id: u64, bytes: &[u8], ext: &str) -> Result<String, String> {
    let dir = root.join("docs");
    fs::create_dir_all(&dir).map_err(|e| format!("docs dir: {e}"))?;
    let safe_ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(8)
        .map(|c| c.to_ascii_lowercase()).collect();
    let name = format!("{id}.{}", if safe_ext.is_empty() { "bin".to_string() } else { safe_ext });
    fs::write(dir.join(&name), bytes).map_err(|e| format!("stage doc: {e}"))?;
    Ok(format!("http://127.0.0.1:{port}/docs/{name}"))
}

fn eval_load(wv: &WebView, url: &str, name: &str, ext: &str, key: &str) {
    let arg = serde_json::json!({ "url": url, "title": name, "fileType": ext, "key": key }).to_string();
    let _ = wv.evaluate_script(&format!("window.__officeLoad({arg});"));
}

/// Create a new Word or Excel tab in the main window, next to open PDF tabs.
///
/// The tab appears at once; the editor itself is embedded a moment later, when
/// the browser is ready for it. Nothing here waits for the bundle: the first
/// launch after an install unpacks it in the background, and waiting for that
/// on the window's own thread is what froze the window for minutes.
pub fn open_tab(s: &mut crate::App, kind: Kind, tx: &mut Tx) -> Option<u64> {
    ensure_channel();
    let title = format!("未命名{}.{}", kind.label(), kind.ext());
    let slot = NativeView::new();
    let id = s.next_id;
    s.next_id += 1;
    let mut tab = crate::tab::Tab::new(id, PathBuf::new());
    tab.title = title.clone();
    tab.office = Some(TabOffice { kind, slot, embedded: false, ready: false, title, attempts: 0, embedding: false, abandoned: false });
    s.tabs.push(tab);
    s.active = s.tabs.len() - 1;
    tx.instant();
    diag(&format!("opened tab {id} {kind:?}"));
    Some(id)
}

/// A Word or Excel tab showing a file that is already on disk.
///
/// The file's bytes are handed to the editor when it is embedded, so the tab
/// opens on the document itself rather than on an empty page.
pub fn open_file(s: &mut crate::App, kind: Kind, path: PathBuf, tx: &mut Tx) -> Option<u64> {
    ensure_channel();
    // A file named by both the launch arguments and the restored session (or by a
    // repeated file-association launch) must not open twice: activate its tab.
    if let Some(i) = s.tabs.iter().position(|t| t.path == path && t.office.is_some()) {
        s.activate(i);
        tx.instant();
        return Some(s.tabs[i].id);
    }
    let title = path.file_name().map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let slot = NativeView::new();
    let id = s.next_id;
    s.next_id += 1;
    let mut tab = crate::tab::Tab::new(id, path);
    tab.title = title.clone();
    tab.office = Some(TabOffice { kind, slot, embedded: false, ready: false, title, attempts: 0, embedding: false, abandoned: false });
    s.tabs.push(tab);
    s.active = s.tabs.len() - 1;
    tx.instant();
    diag(&format!("opened file tab {id} {kind:?}"));
    Some(id)
}

/// Called from App::poll: embed pending WebView2 children once Rune has presented
/// their NativeView containers, and apply commands sent from editor IPC.
pub fn tick(s: &mut crate::App, tx: &mut Tx) -> bool {
    let mut changed = false;
    // A WebView2 child starts with a dark surface before its host page paints;
    // keep the pale placeholder over it until the bridge reports ready.
    let ready: Vec<u64> = READY_TABS.lock().unwrap().iter().copied().collect();
    for id in ready {
        if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id)
            && let Some(o) = t.office.as_mut()
            && !o.ready
        {
            o.ready = true;
            changed = true;
        }
    }
    // The fixed browser runtime inside the bundle, once the background unpack
    // has put it there.
    fix_runtime();
    static BOOT_TAB: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !BOOT_TAB.swap(true, std::sync::atomic::Ordering::Relaxed) {
        if s.tabs.is_empty() && !s.headless {
            s.new_start_tab(None);
            if let Some(t) = s.tabs.iter_mut().find(|t| t.start) { t.title = "首页".into(); }
            changed = true;
        }
        match std::env::var("JIANJI_OPEN_OFFICE").as_deref() {
            Ok("doc") => { changed |= open_tab(s, Kind::Doc, tx).is_some(); }
            Ok("sheet") => { changed |= open_tab(s, Kind::Sheet, tx).is_some(); }
            Ok("all") => {
                changed |= open_tab(s, Kind::Doc, tx).is_some();
                changed |= open_tab(s, Kind::Sheet, tx).is_some();
                s.open_path(PathBuf::from("D:/test.pdf"));
            }
            Ok("docfile") | Ok("sheetfile") => {
                // Opens a real file, for checking that a document with content renders
                // (fonts, CJK text) rather than an empty editor. The file itself is loaded
                // once the editor is embedded (see the JIANJI_OFFICE_FILE branch below).
                let kind = if std::env::var("JIANJI_OPEN_OFFICE").as_deref() == Ok("docfile") {
                    Kind::Doc
                } else {
                    Kind::Sheet
                };
                changed |= open_tab(s, kind, tx).is_some();
            }
            _ => {}
        }
        if let Ok(idx) = std::env::var("JIANJI_ACTIVE_TAB").and_then(|s| s.parse::<usize>().map_err(|_| std::env::VarError::NotPresent))
            && idx < s.tabs.len()
        {
            s.activate(idx);
            changed = true;
        }
    }
    let mut cmds = Vec::new();
    CMD_RX.with(|c| {
        if let Some(rx) = c.borrow().as_ref() {
            while let Ok(cmd) = rx.try_recv() { cmds.push(cmd); }
        }
    });
    // Files opened as documents (a `.docx` from the file dialog, a drop, the
    // recent list): they open in the editor their kind belongs in.
    let files: Vec<(Kind, PathBuf)> = std::mem::take(&mut s.pending_office);
    for (kind, path) in files {
        changed |= open_file(s, kind, path, tx).is_some();
    }
    for cmd in cmds {
        match cmd {
            Cmd::New(kind) => { changed |= open_tab(s, kind, tx).is_some(); }
            Cmd::Close(id) => {
                READY_TABS.lock().unwrap().retain(|x| *x != id);
                if let Some(i) = s.tabs.iter().position(|t| t.id == id) {
                    // close_tab calls on_tab_closed, which releases the WebView
                    // and its resize hook together.
                    s.close_tab(i);
                    changed = true;
                } else {
                    on_tab_closed(id);
                }
            }
            Cmd::Open(id, kind) => {
                if let Some(path) = pick_open(kind)
                    && let Ok(bytes) = fs::read(&path)
                {
                    let name = path.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or(kind.ext()).to_string();
                    if let Some(i) = s.tabs.iter().position(|t| t.id == id) {
                        s.tabs[i].title = name.clone();
                    }
                    let staged = office_root().zip(shared()).and_then(|(root, sh)| {
                        stage_doc(&root, sh.server.port, id, &bytes, &ext).ok()
                    });
                    WEBVIEWS.with(|map| {
                        if let Some(e) = map.borrow().get(&id) {
                            e.state.borrow_mut().current_name = name.clone();
                            e.state.borrow_mut().pending_save = Some(path.clone());
                            if let Some(url) = staged {
                                eval_load(&e.webview, &url, &name, &ext, &format!("jianji-{id}-{}", name.len()));
                            }
                        }
                    });
                    changed = true;
                }
            }
            Cmd::SaveAs(id, kind) => {
                let suggested = s.tabs.iter().find(|t| t.id == id).map(|t| t.title.clone())
                    .unwrap_or_else(|| format!("未命名{}.{}", kind.label(), kind.ext()));
                if let Some(path) = pick_save(kind, &suggested) {
                    WEBVIEWS.with(|map| {
                        if let Some(e) = map.borrow().get(&id) {
                            e.state.borrow_mut().pending_save = Some(path);
                            let _ = e.webview.evaluate_script("window.__officeSave();");
                        }
                    });
                }
            }
        }
    }
    // Tabs whose editor is not embedded yet. Two things can hold that back: the
    // offline bundle is still being unpacked in the background (the first launch
    // after an install), and the native slot is not in the window yet because
    // the tab was laid out after this pass. Rune redraws on demand, so without a
    // wake of its own the loop would simply stop here and leave the tab blank.
    //
    // Only the tab on screen is worked on: the view holds the native slot of the
    // active tab alone, so a slot that belongs to a tab in the background is
    // never mounted in the window and could not take a browser child.
    let active = s.active;
    static TICK_N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let tick_n = TICK_N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if tick_n % 60 == 0 || tick_n < 4 {
        let info: Vec<String> = s.tabs.iter().enumerate().map(|(i, t)| match &t.office {
            Some(o) => format!(
                "[{i}#{} {:?} emb={} ing={} ab={} att={} win={}]",
                t.id, o.kind, o.embedded, o.embedding, o.abandoned, o.attempts, o.slot.in_window()
            ),
            None => format!("[{i}#{} pdf]", t.id),
        }).collect();
        diag(&format!("tick {tick_n} active={active} root={} {}", office_root().is_some(), info.join(" ")));
    }
    let waiting: Vec<(u64, Kind, NativeView, String, PathBuf)> = s.tabs.iter()
        .enumerate()
        .filter(|(i, _)| *i == active)
        .filter_map(|(_, t)| t.office.as_ref()
            .filter(|o| !o.embedded && !o.embedding && !o.abandoned)
            .map(|o| (t.id, o.kind, o.slot.clone(), o.title.clone(), t.path.clone())))
        .collect();
    for (id, kind, slot, title, path) in waiting {
        let attempts = s.tabs.iter().find(|t| t.id == id)
            .and_then(|t| t.office.as_ref()).map(|o| o.attempts).unwrap_or(0);
        if attempts >= 8 {
            diag(&format!("editor {id} gave up after {attempts} attempts"));
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id)
                && let Some(o) = t.office.as_mut()
            {
                o.abandoned = true;
            }
            continue;
        }
        // The bundle is unpacked in the background on the first launch after an
        // install. Until it is out there is nothing to embed, and the tab says
        // so; come back for it. The window is not asked to redraw for this: the
        // note over the slot does not change, and a redraw on every attempt
        // would spin the CPU while a gigabyte is being unpacked.
        if office_root().is_none() {
            if tick_n % 40 == 0 {
                diag(&format!("editor not ready yet for tab {id}"));
            }
            tx.wake_after(std::time::Duration::from_millis(400));
            continue;
        }
        // The slot is mounted into the window when the tab is laid out, and the
        // browser child needs that host window: the child is created as a
        // sibling inside the slot's container, and a container that is not in
        // the window yet has no place to put it. So the attempt waits for the
        // layout to pass. The pass is asked for again, so the mount that the
        // next paint does is noticed right away.
        if !slot.in_window() {
            tx.wake_after(std::time::Duration::from_millis(16));
            changed = true;
            continue;
        }
        // Creating the browser child pumps the window's messages, and a message
        // that comes back runs this poll again. The tab is marked as being
        // embedded before the work starts, so that second pass sees the work
        // already under way and leaves it alone.
        if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id)
            && let Some(o) = t.office.as_mut()
        {
            o.embedding = true;
        }
        match embed(id, kind, &slot, &title, &path) {
            Ok(()) => {
                diag(&format!("embedded {id} {kind:?}"));
                if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id)
                    && let Some(o) = t.office.as_mut()
                {
                    o.embedded = true;
                    o.embedding = false;
                }
            }
            Err(e) => {
                diag(&format!("embed {id} failed: {e}"));
                if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id)
                    && let Some(o) = t.office.as_mut()
                {
                    o.embedding = false;
                    o.attempts += 1;
                }
                tx.wake_after(std::time::Duration::from_millis(500));
            }
        }
        changed = true;
    }
    // The tab on screen has no editor in it yet, so ask for another pass: the
    // embed has to happen even when nothing else in the window changed.
    if let Some(o) = s.tabs.get(active).and_then(|t| t.office.as_ref())
        && !o.embedded && !o.embedding && !o.abandoned
    {
        tx.wake_after(std::time::Duration::from_millis(16));
    }
    changed
}

/// The document the editor opens: the tab's own file, a diagnostic override, or
/// a blank template.
fn document_for(path: &Path, kind: Kind, title: &str, root: &Path) -> (Vec<u8>, String, String) {
    // A diagnostic run that names a file loads that file instead of a blank one, so the
    // rendering of a real document (fonts, CJK text) can be checked.
    let named = std::env::var_os("JIANJI_OFFICE_FILE").map(PathBuf::from).filter(|p| p.is_file());
    for file in named.iter().chain(std::iter::once(&path.to_path_buf())) {
        if file.as_os_str().is_empty() || !file.is_file() { continue; }
        let Ok(bytes) = fs::read(file) else { continue };
        let name = file.file_name().map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_else(|| title.to_string());
        let ext = file.extension().and_then(|x| x.to_str()).unwrap_or(kind.ext()).to_string();
        return (bytes, name, ext);
    }
    let blank = fs::read(root.join(kind.blank())).unwrap_or_default();
    (blank, title.to_string(), kind.ext().to_string())
}

fn embed(id: u64, kind: Kind, slot: &NativeView, title: &str, path: &Path) -> Result<(), String> {
    let started = std::time::Instant::now();
    diag(&format!("embed start {id} {kind:?} in_window={}", slot.in_window()));
    let root = office_root().ok_or("no ONLYOFFICE bundle")?;
    // The shared server and browser environment: a second tab reuses both, so it
    // opens against a browser that is already running with its cache warm.
    let shared = shared().ok_or("no office bundle")?;
    let port = shared.server.port;
    let ready = started.elapsed();
    let (template, title, ext) = document_for(path, kind, title, &root);
    let doc_url = stage_doc(&root, port, id, &template, &ext)?;
    let init = format!(
        "window.__officeTemplate = {}; {}",
        serde_json::json!({ "url": doc_url, "title": title, "fileType": ext, "key": format!("jianji-{id}") }),
        include_str!("../../assets/office/onlyoffice-bridge.js")
    );
    let mut ctx = shared.context.borrow_mut();
    let state = Rc::new(RefCell::new(OfficeState {
        // A file opened from disk is saved back to itself; a new document has
        // nowhere yet, and goes to the app's own folder until it is saved under
        // a name of its own.
        pending_save: path.is_file().then(|| path.to_path_buf()),
        current_name: title.to_string(),
    }));
    let st = state.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_initialization_script(init)
        .with_url(format!("http://127.0.0.1:{port}/host.html"))
        .with_ipc_handler(move |req: Request<String>| {
            let body = req.body();
            diag(&format!("ipc {id} {}", &body[..body.len().min(140)]));
            let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return };
            let Some(t) = v.get("type").and_then(|x| x.as_str()) else { return };
            if t == "bridge-ready" {
                let mut ready = READY_TABS.lock().unwrap();
                if !ready.contains(&id) { ready.push(id); }
            }
            match t {
                "onlyoffice-open" => emit(Cmd::Open(id, kind)),
                "onlyoffice-saveas-request" => emit(Cmd::SaveAs(id, kind)),
                "onlyoffice-new" => {
                    let k = match v.get("kind").and_then(|x| x.as_str()) {
                        Some("sheet") => Kind::Sheet,
                        _ => Kind::Doc,
                    };
                    emit(Cmd::New(k));
                }
                "onlyoffice-request-close" => emit(Cmd::Close(id)),
                "onlyoffice-saved" | "onlyoffice-saveas" => {
                    if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
                        let result = save_stream(kind, body, &st.borrow());
                        match result {
                            Ok(path) => {
                                diag(&format!("saved {}", path.display()));
                                st.borrow_mut().pending_save = Some(path);
                            }
                            Err(e) => diag(&format!("save failed: {e}")),
                        }
                    }
                }
                _ => {}
            }
        })
        // WebView2's own default surface is black until Chromium paints its first frame.
        // During a tab switch or a window resize that black surface shows through for a
        // frame; a light default background keeps the transition clean instead of flashing.
        .with_background_color((0xf7, 0xf8, 0xfa, 0xff));
    // The environment the first editor made is shared with the rest: WebView2
    // allows one environment per user data folder, and a second request for the
    // same folder never answers, so the editor that asked for it waits for
    // ever.
    let shared_env = shared.environment.borrow().clone();
    let has_env = shared_env.is_some();
    let builder = match shared_env {
        Some(env) => builder.with_environment(env),
        None => builder,
    };
    // A Windows that refuses to create the restricted token Chromium's sandbox is
    // built on kills every child process with exit code 5, and the editor never
    // appears. The editors load nothing but the bundle inside the executable and
    // a page from 127.0.0.1, so the sandbox has no remote content to contain.
    // The arguments belong to the environment, so they are only given to the
    // editor that makes it.
    let builder = if has_env || sandbox::sandbox_enabled() {
        builder
    } else {
        builder.with_additional_browser_args(sandbox::no_sandbox_args())
    };
    let webview = builder.build_as_child(slot).map_err(|e| e.to_string())?;
    let webview = Rc::new(webview);
    if shared.environment.borrow().is_none() {
        *shared.environment.borrow_mut() = Some(webview.environment());
    }
    let container = install_resize_hook(slot, webview.clone()).unwrap_or(0);
    diag(&format!(
        "embed {id} {kind:?} in {:.0} ms (ready {:.0} ms)",
        started.elapsed().as_secs_f64() * 1000.0,
        ready.as_secs_f64() * 1000.0
    ));
    WEBVIEWS.with(|map| {
        map.borrow_mut().insert(id, Embedded { webview, state, container });
    });
    Ok(())
}

/// The Rune element hosting the active Office tab's WebView2 child window.
///
/// Until the editor is embedded the slot is an empty window, and what shows
/// through it is what this element paints: a note that the editors are still
/// being made ready, so the first launch after an install does not look like a
/// blank page that never fills in.
pub fn view(s: &crate::App) -> Option<rune::El> {
    let tab = s.tab()?;
    let o = tab.office.as_ref()?;
    // A WebView2 child HWND cannot follow a layout tween frame by frame: any
    // transition on the slot makes the embedded browser lag behind the tab and
    // window, which is what produced the stutter and black flashes on switch.
    let mut e = rune::el().key(format!("office-view-{}", tab.id)).w_full().grow(1.0).min_h(0.0)
        .fill(Color { r: 0.969, g: 0.973, b: 0.980, a: 1.0 })
        .instant_changes().transition(rune::Transition::none())
        .native_view(&o.slot);
    if !o.embedded || !o.ready {
        e = e.child(preparing(o.kind));
    }
    Some(e)
}

/// What the tab says while the editors are still being unpacked.
fn preparing(kind: Kind) -> rune::El {
    let grey = Color { r: 0.55, g: 0.57, b: 0.62, a: 1.0 };
    rune::col().w_full().h_full().center().gap(8.0)
        .child(rune::text(format!("正在准备{}编辑器…", kind.label()))
            .font(rune::TextStyle::new(14.0, 600.0)).color(grey))
        .child(rune::text("首次启动要把编辑器解压到本机，完成后即可使用")
            .font(rune::TextStyle::new(12.0, 400.0)).color(grey.alpha(0.8)))
}

/// Called when a tab closes so its WebView2 controller is released.
pub fn on_tab_closed(id: u64) {
    READY_TABS.lock().unwrap().retain(|x| *x != id);
    // Holding the Rc<WebView> in RESIZE_WEBVIEWS kept the controller alive after
    // the tab was gone, and a reused container HWND could get bounds from the
    // previous tab's view. Drop both when the tab closes.
    let removed = WEBVIEWS.with(|map| map.borrow_mut().remove(&id).map(|e| e.container));
    if let Some(key) = removed {
        RESIZE_WEBVIEWS.with(|m| { m.borrow_mut().remove(&key); });
        ORIG_PROCS.with(|m| { m.borrow_mut().remove(&key); });
        LAST_SIZES.with(|m| { m.borrow_mut().remove(&key); });
    }
}

thread_local! {
    /// Last synchronized size per container HWND. A single global value skipped
    /// updates whenever two containers happened to have the same size.
    static LAST_SIZES: std::cell::RefCell<HashMap<isize, (u32, u32)>> = RefCell::new(HashMap::new());
}

/// Resize the WRY_WEBVIEW child HWND whenever Rune resizes the NativeView
/// container child HWND. `build_as_child` otherwise leaves it at CW_USEDEFAULT.
unsafe extern "system" fn container_wndproc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM,
) -> LRESULT {
    // Rune paints the window behind this child; never let DefWindowProc erase it
    // with the default black brush during a maximize/restore or tab switch.
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_SIZE || msg == WM_WINDOWPOSCHANGED {
        let mut rc = windows::Win32::Foundation::RECT::default();
        if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok() {
            let w = (rc.right - rc.left).max(0) as u32;
            let h = (rc.bottom - rc.top).max(0) as u32;
            if w > 0 && h > 0 {
                let key = hwnd.0 as isize;
                let same = LAST_SIZES.with(|m| m.borrow().get(&key).copied() == Some((w, h)));
                if !same {
                    LAST_SIZES.with(|m| { m.borrow_mut().insert(key, (w, h)); });
                    if let Ok(child) = unsafe { GetWindow(hwnd, GW_CHILD) } {
                        let _ = unsafe { SetWindowPos(child, None, 0, 0, w as i32, h as i32,
                            SWP_NOZORDER | SWP_NOACTIVATE) };
                    }
                    // WebView2's controller bounds are cached separately from the HWND;
                    // tell it to fill the resized container in physical pixels.
                    let wv = RESIZE_WEBVIEWS.with(|m| m.borrow().get(&key).cloned());
                    if let Some(wv) = wv {
                        let bounds = wry::Rect {
                            position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
                            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(w, h)),
                        };
                        let _ = wv.set_bounds(bounds);
                    }
                }
            }
        }
    }
    let orig = ORIG_PROCS.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()).unwrap_or(0);
    if orig != 0 {
        unsafe { CallWindowProcW(std::mem::transmute::<isize, windows::Win32::UI::WindowsAndMessaging::WNDPROC>(orig), hwnd, msg, wparam, lparam) }
    } else {
        unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

fn install_resize_hook(slot: &NativeView, webview: Rc<WebView>) -> Option<isize> {
    let Ok(handle) = slot.window_handle() else { return None };
    let RawWindowHandle::Win32(win) = handle.as_raw() else { return None };
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut hwnd = HWND(win.hwnd.get() as *mut core::ffi::c_void);
    // Rune's NativeView handle may be the clip, the container, or the newly
    // created WRY_WEBVIEW child; normalise to `RuneNativeViewContainer`.
    for _ in 0..3 {
        let mut name = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
        let cls = String::from_utf16_lossy(&name[..n]);
        if cls == "RuneNativeViewContainer" { break; }
        let next = if cls == "WRY_WEBVIEW" {
            unsafe { GetParent(hwnd) }.unwrap_or_default()
        } else {
            unsafe { GetWindow(hwnd, GW_CHILD) }.unwrap_or_default()
        };
        if next.0.is_null() { return None; }
        hwnd = next;
    }
    let key = hwnd.0 as isize;
    RESIZE_WEBVIEWS.with(|m| m.borrow_mut().insert(key, webview.clone()));
    let exists = ORIG_PROCS.with(|m| m.borrow().contains_key(&key));
    if exists { return Some(key); }
    unsafe {
        let orig = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, container_wndproc as *const () as isize);
        if orig != 0 {
            ORIG_PROCS.with(|m| m.borrow_mut().insert(key, orig));
        }
        let mut rc = windows::Win32::Foundation::RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (w, h) = ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32);
        LAST_SIZES.with(|m| { m.borrow_mut().insert(key, (w, h)); });
        if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
            let _ = SetWindowPos(child, None, 0, 0, w as i32, h as i32,
                SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let bounds = wry::Rect {
            position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(w, h)),
        };
        let _ = webview.set_bounds(bounds);
    }
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file opens in the editor that reads it. This is the routing the whole
    /// product turns on: without it every file, whatever it is, went to the PDF
    /// reader, which of course could not read it.
    #[test]
    fn a_file_opens_in_the_editor_that_reads_it() {
        assert_eq!(Kind::for_path(Path::new("a.docx")), Some(Kind::Doc));
        assert_eq!(Kind::for_path(Path::new("a.DOCX")), Some(Kind::Doc));
        assert_eq!(Kind::for_path(Path::new("a.rtf")), Some(Kind::Doc));
        assert_eq!(Kind::for_path(Path::new("a.odt")), Some(Kind::Doc));
        assert_eq!(Kind::for_path(Path::new("a.xlsx")), Some(Kind::Sheet));
        assert_eq!(Kind::for_path(Path::new("a.xls")), Some(Kind::Sheet));
        assert_eq!(Kind::for_path(Path::new("a.csv")), Some(Kind::Sheet));
        // A PDF is the reader's, and anything else is too.
        assert_eq!(Kind::for_path(Path::new("a.pdf")), None);
        assert_eq!(Kind::for_path(Path::new("a")), None);
        assert_eq!(Kind::for_path(Path::new("a.png")), None);
    }

    /// A tab with a file opens that file, and one without opens a blank
    /// document of its kind.
    #[test]
    fn a_tab_with_a_file_opens_that_file() {
        let dir = std::env::temp_dir();
        let path = dir.join("jianji-office-routing-test.docx");
        std::fs::write(&path, b"PK\x03\x04jianji").unwrap();
        let (bytes, name, ext) = document_for(&path, Kind::Doc, "标题", &dir);
        assert_eq!(bytes, b"PK\x03\x04jianji");
        assert_eq!(name, "jianji-office-routing-test.docx");
        assert_eq!(ext, "docx");
        let _ = std::fs::remove_file(&path);
    }
}

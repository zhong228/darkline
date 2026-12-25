//! Unified WPS-style Office tabs embedded into the main Rune window.
//!
//! Word and Excel editors are ONLYOFFICE's offline static bundle (AGPLv3),
//! served from 127.0.0.1 and hosted by WebView2 as a child of a
//! `rune::NativeView` slot in the main window's tab body. PDF tabs keep Rune's
//! native canvas. All file types share one window, one tab strip, and one
//! "Home" screen; switching tabs preserves each editor's live state.

mod bundle;
mod http;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use base64::Engine;
use rune::{NativeView, Tx};
use wry::{WebView, WebViewBuilder, WebContext, http::Request};
use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GW_CHILD, GetClientRect, GetParent, GetWindow, SetWindowLongPtrW, SetWindowPos,
    GWLP_WNDPROC, SWP_NOACTIVATE, SWP_NOZORDER, WM_SIZE,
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
}

/// State attached to an Office tab in `Tab::office`.
pub struct TabOffice {
    pub kind: Kind,
    pub slot: NativeView,
    pub embedded: bool,
    pub title: String,
}

struct Embedded {
    webview: Rc<WebView>,
    state: Rc<RefCell<OfficeState>>,
    _server: http::Server,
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
            return;
        }
    }
}

fn office_root() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("JIANJI_OFFICE_WEB") {
        let path = PathBuf::from(p);
        if path.join("onlyoffice.html").exists() { return Some(path); }
    }
    if let Some((office, _)) = bundle::beside(&std::env::current_exe().ok()?.parent()?) {
        return Some(office);
    }
    if let Some((office, webview)) = bundle::ensure() {
        if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_none() {
            set_fixed_env(&webview);
        }
        return Some(office);
    }
    None
}

fn save_dir() -> Option<PathBuf> {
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
        let title = wstr("打开文档");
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
    if let Some(parent) = target.parent() { fs::create_dir_all(parent).ok(); }
    if fs::read(&target).ok().as_deref() != Some(bytes.as_slice()) {
        fs::write(&target, bytes).map_err(|e| e.to_string())?;
    }
    Ok(target)
}

fn eval_load(wv: &WebView, bytes: &[u8], name: &str, ext: &str) {
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    let args = serde_json::json!([b64, name, ext]).to_string();
    let _ = wv.evaluate_script(&format!("window.__officeLoad.apply(null, {args});"));
}

/// Create a new Word or Excel tab in the main window, next to open PDF tabs.
pub fn open_tab(s: &mut crate::App, kind: Kind, tx: &mut Tx) -> Option<u64> {
    ensure_channel();
    let root = office_root()?;
    let title = format!("未命名{}.{}", kind.label(), kind.ext());
    let slot = NativeView::new();
    let id = s.next_id;
    s.next_id += 1;
    let mut tab = crate::tab::Tab::new(id, PathBuf::new());
    tab.title = title.clone();
    tab.office = Some(TabOffice { kind, slot, embedded: false, title });
    s.tabs.push(tab);
    s.active = s.tabs.len() - 1;
    tx.instant();
    diag(&format!("opened tab {id} {kind:?} root={}", root.display()));
    Some(id)
}

/// Called from App::poll: embed pending WebView2 children once Rune has presented
/// their NativeView containers, and apply commands sent from editor IPC.
pub fn tick(s: &mut crate::App, tx: &mut Tx) -> bool {
    let mut changed = false;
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
    for cmd in cmds {
        match cmd {
            Cmd::New(kind) => { changed |= open_tab(s, kind, tx).is_some(); }
            Cmd::Close(id) => {
                WEBVIEWS.with(|w| w.borrow_mut().remove(&id));
                if let Some(i) = s.tabs.iter().position(|t| t.id == id) {
                    s.close_tab(i);
                    changed = true;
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
                    WEBVIEWS.with(|map| {
                        if let Some(e) = map.borrow().get(&id) {
                            e.state.borrow_mut().current_name = name.clone();
                            e.state.borrow_mut().pending_save = Some(path.clone());
                            eval_load(&e.webview, &bytes, &name, &ext);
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
    let pending: Vec<(u64, Kind, NativeView, String)> = s.tabs.iter()
        .filter_map(|t| t.office.as_ref().filter(|o| !o.embedded && o.slot.in_window())
            .map(|o| (t.id, o.kind, o.slot.clone(), o.title.clone())))
        .collect();
    for (id, kind, slot, title) in pending {
        if let Some(i) = s.tabs.iter().position(|t| t.id == id)
            && let Some(o) = s.tabs[i].office.as_mut()
        {
            o.embedded = true;
        }
        match embed(id, kind, &slot, &title) {
            Ok(()) => diag(&format!("embedded {id} {kind:?}")),
            Err(e) => diag(&format!("embed {id} failed: {e}")),
        }
        changed = true;
    }
    changed
}

fn embed(id: u64, kind: Kind, slot: &NativeView, title: &str) -> Result<(), String> {
    let root = office_root().ok_or("no ONLYOFFICE bundle")?;
    let server = http::serve(root.clone()).ok_or("http serve failed")?;
    let port = server.port;
    let template = fs::read(root.join(kind.blank())).map_err(|e| e.to_string())?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&template);
    let init = format!(
        "window.__officeTemplate = {}; {}",
        serde_json::json!({ "b64": b64, "title": title, "fileType": kind.ext() }),
        include_str!("../../assets/office/onlyoffice-bridge.js")
    );
    let data_dir = std::env::var_os("JIANJI_OFFICE_WEBVIEW2_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("jianji-office-webview2"));
    let mut ctx = WebContext::new(Some(data_dir));
    let state = Rc::new(RefCell::new(OfficeState {
        pending_save: None,
        current_name: title.to_string(),
    }));
    let st = state.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_initialization_script(init)
        .with_url(format!("http://127.0.0.1:{port}/host.html"))
        .with_ipc_handler(move |req: Request<String>| {
            let body = req.body();
            diag(&format!("ipc {id} {}", &body[..body.len().min(140)]));
            let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return };
            let Some(t) = v.get("type").and_then(|x| x.as_str()) else { return };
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
        .build_as_child(slot)
        .map_err(|e| e.to_string())?;
    let webview = Rc::new(webview);
    install_resize_hook(slot, webview.clone());
    WEBVIEWS.with(|map| {
        map.borrow_mut().insert(id, Embedded { webview, state, _server: server });
    });
    Ok(())
}

/// The Rune element hosting the active Office tab's WebView2 child window.
pub fn view(s: &crate::App) -> Option<rune::El> {
    let tab = s.tab()?;
    let o = tab.office.as_ref()?;
    Some(rune::el().key(format!("office-view-{}", tab.id)).w_full().grow(1.0).min_h(0.0).native_view(&o.slot))
}

/// Called when a tab closes so its WebView2 controller is released.
pub fn on_tab_closed(id: u64) {
    WEBVIEWS.with(|map| { map.borrow_mut().remove(&id); });
}

/// Resize the WRY_WEBVIEW child HWND whenever Rune resizes the NativeView
/// container child HWND. `build_as_child` otherwise leaves it at CW_USEDEFAULT.
unsafe extern "system" fn container_wndproc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM,
) -> LRESULT {
    if msg == WM_SIZE {
        let w = (lparam.0 as u32) & 0xffff;
        let h = (lparam.0 as u32) >> 16;
        if let Ok(child) = unsafe { GetWindow(hwnd, GW_CHILD) } {
            let _ = unsafe { SetWindowPos(child, None, 0, 0, w as i32, h as i32,
                SWP_NOZORDER | SWP_NOACTIVATE) };
        }
        // WebView2's controller bounds are cached separately from the HWND;
        // tell it to fill the resized container.
        let wv = RESIZE_WEBVIEWS.with(|m| m.borrow().get(&(hwnd.0 as isize)).cloned());
        if let Some(wv) = wv {
            let bounds = wry::Rect {
                position: wry::dpi::Position::Logical(wry::dpi::LogicalPosition::new(0.0, 0.0)),
                size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(w, h)),
            };
            let _ = wv.set_bounds(bounds);
        }
    }
    let orig = ORIG_PROCS.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()).unwrap_or(0);
    if orig != 0 {
        unsafe { CallWindowProcW(std::mem::transmute::<isize, windows::Win32::UI::WindowsAndMessaging::WNDPROC>(orig), hwnd, msg, wparam, lparam) }
    } else {
        unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

fn install_resize_hook(slot: &NativeView, webview: Rc<WebView>) {
    let Ok(handle) = slot.window_handle() else { return };
    let RawWindowHandle::Win32(win) = handle.as_raw() else { return };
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
        if next.0.is_null() { return; }
        hwnd = next;
    }
    let key = hwnd.0 as isize;
    RESIZE_WEBVIEWS.with(|m| m.borrow_mut().insert(key, webview.clone()));
    let exists = ORIG_PROCS.with(|m| m.borrow().contains_key(&key));
    if exists { return; }
    unsafe {
        let orig = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, container_wndproc as *const () as isize);
        if orig != 0 {
            ORIG_PROCS.with(|m| m.borrow_mut().insert(key, orig));
        }
        let mut rc = windows::Win32::Foundation::RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (w, h) = ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32);
        if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
            let _ = SetWindowPos(child, None, 0, 0, w as i32, h as i32,
                SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let bounds = wry::Rect {
            position: wry::dpi::Position::Logical(wry::dpi::LogicalPosition::new(0.0, 0.0)),
            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(w, h)),
        };
        let _ = webview.set_bounds(bounds);
    }
}

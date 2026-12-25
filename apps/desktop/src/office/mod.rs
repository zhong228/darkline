//! Embedded ONLYOFFICE offline editor (AGPLv3) hosted by a loopback HTTP server.
//!
//! The PDF reader's own canvas is Rune/Direct2D; the Office editors run in a
//! WebView2 window loading ONLYOFFICE's static bundle (`web-apps`, `sdkjs`,
//! `x2t.wasm`) served from 127.0.0.1 on an ephemeral port. Files are injected as
//! base64 buffers and saved back via `onlyoffice-saved` file streams, so no
//! document bytes ever leave the machine.

mod bundle;
mod http;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use base64::Engine;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::EventLoopBuilderExtWindows;
use tao::window::WindowBuilder;
use wry::{WebView, WebViewBuilder, WebContext, http::Request};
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
    fn label(self) -> &'static str {
        match self { Kind::Doc => "文档", Kind::Sheet => "表格" }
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

pub struct Handle {
    pub tx: Sender<()>,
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
/// Called once at process startup.
fn set_fixed_env(dir: &Path) {
    // Win32 SetEnvironmentVariableW is safe after threads start;
    // Rust's env::set_var mutates the CRT environment and is UB here.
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
    if let Some((office, webview)) = bundle::ensure()
        && std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_none()
    {
        set_fixed_env(&webview);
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
        let s = String::from_utf16_lossy(name.as_wide());
        Some(PathBuf::from(s))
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

struct OfficeState {
    pending_save: Option<PathBuf>,
    current_name: String,
    webview: Option<WebView>,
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
        let dir = save_dir().unwrap_or_default();
        dir.join(name)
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
    let script = format!("window.__officeLoad.apply(null, {args});");
    let _ = wv.evaluate_script(&script);
}

/// Open an embedded ONLYOFFICE Word or Excel editor window.
pub fn open(kind: Kind) -> Option<Handle> {
    let (tx, _rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name(format!("office-{kind:?}"))
        .spawn(move || { run(kind); })
        .ok()?;
    Some(Handle { tx })
}

/// Blocking variant used by the `--office-doc` / `--office-sheet` entry points.
pub fn run(kind: Kind) -> Option<()> {
    let root = office_root()?;
    let server = http::serve(root.clone())?;
    let port = server.port;
    let template = fs::read(root.join(kind.blank())).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&template);
    let title = format!("简极Office · {}（基于 ONLYOFFICE）", kind.label());
    let init = format!(
        "window.__officeTemplate = {}; {}",
        serde_json::json!({ "b64": b64, "title": format!("未命名{}.{}", kind.label(), kind.ext()), "fileType": kind.ext() }),
        include_str!("../../assets/office/onlyoffice-bridge.js")
    );
    diag(&format!("open kind={kind:?} root={} port={port}", root.display()));

    let event_loop = EventLoopBuilder::new().with_any_thread(true).build();
    let window = match WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(1360, 880))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => { diag(&format!("window failed: {e}")); return None; }
    };
    let data_dir = std::env::var_os("JIANJI_OFFICE_WEBVIEW2_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("jianji-office-webview2"));
    let mut ctx = WebContext::new(Some(data_dir));
    let state = Rc::new(RefCell::new(OfficeState {
        pending_save: None,
        current_name: format!("未命名{}.{}", kind.label(), kind.ext()),
        webview: None,
    }));
    let st_ipc = state.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_initialization_script(init)
        .with_url(format!("http://127.0.0.1:{port}/host.html"))
        .with_ipc_handler(move |req: Request<String>| {
            let body = req.body();
            diag(&format!("ipc {}", &body[..body.len().min(160)]));
            let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return };
            let Some(t) = v.get("type").and_then(|x| x.as_str()) else { return };
            match t {
                "onlyoffice-open" => {
                    if let Some(path) = pick_open(kind)
                        && let Ok(bytes) = fs::read(&path)
                    {
                        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or(kind.ext()).to_string();
                        let mut s = st_ipc.borrow_mut();
                        s.current_name = name.clone();
                        s.pending_save = Some(path.clone());
                        if let Some(wv) = s.webview.as_ref() { eval_load(wv, &bytes, &name, &ext); }
                    }
                }
                "onlyoffice-saveas-request" => {
                    let current = st_ipc.borrow().current_name.clone();
                    if let Some(path) = pick_save(kind, &current) {
                        st_ipc.borrow_mut().pending_save = Some(path);
                        if let Some(wv) = st_ipc.borrow().webview.as_ref() {
                            let _ = wv.evaluate_script("window.__officeSave();");
                        }
                    }
                }
                "onlyoffice-new" => {
                    let k = match v.get("kind").and_then(|x| x.as_str()) {
                        Some("sheet") => Kind::Sheet,
                        _ => Kind::Doc,
                    };
                    open(k);
                }
                "onlyoffice-close" => {
                    // tao has no direct window close handle here; the user can use the OS X.
                }
                "onlyoffice-saved" | "onlyoffice-saveas" => {
                    if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
                        let mut s = st_ipc.borrow_mut();
                        match save_stream(kind, body, &s) {
                            Ok(path) => {
                                diag(&format!("saved {}", path.display()));
                                s.pending_save = Some(path);
                            }
                            Err(e) => diag(&format!("save failed: {e}")),
                        }
                    }
                }
                _ => {}
            }
        })
        .build(&window);
    // Keep the WebView alive in `state` for the whole event loop. Dropping it
    // destroys the WebView2 controller and its browser process immediately.
    let wv = match webview {
        Ok(wv) => { diag("webview built"); wv }
        Err(e) => { diag(&format!("webview build failed: {e}")); return None; }
    };
    state.borrow_mut().webview = Some(wv);
    let _server = server;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *control_flow = ControlFlow::Exit;
        }
    })
}

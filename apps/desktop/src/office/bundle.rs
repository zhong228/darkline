//! Self-contained Office bundle: a zstd-compressed ZIP of the trimmed ONLYOFFICE
//! offline editors and the fixed-version WebView2 runtime, appended to the app
//! executable by `scripts/office-bundle.py`. Both the portable download and the
//! installed executable carry the bundle, so installing the setup alone gives
//! fully working Word, Excel and PDF with no extra resource pack.
//!
//! Windows PE ignores trailing bytes, so each download stays one executable.
//! On first Office launch the bundle is unpacked once into the app's cache folder
//! beside the executable and its paths are published through the environment for
//! `office::prepare()` and `office::office_root()`.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 16] = b"JIANJIOFFICEPAY2";
const FOOTER: u64 = 32;

/// The folder the bundle is unpacked into.
///
/// The same folder for the installed app and the portable one, so the WebView2
/// disk cache lives with the bundle instead of in the temporary folder, which
/// Windows empties now and then: a cold browser cache is what made a new tab
/// slow to open.
pub fn cache_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // Portable builds keep their unpacked bundle beside the executable (D:),
    // never on C:. Detect the appended footer or a `portable` marker.
    let portable = {
        let mut f = File::open(&exe).ok();
        f.as_mut().and_then(|file| {
            let len = file.metadata().ok()?.len();
            if len < FOOTER { return Some(false); }
            file.seek(SeekFrom::End(-(FOOTER as i64))).ok()?;
            let mut footer = [0u8; 32];
            file.read_exact(&mut footer).ok()?;
            Some(&footer[..16] == MAGIC)
        }).unwrap_or(false)
    } || crate::portable::on();
    Some(if portable {
        exe.parent()?.join(format!("{} Data", crate::brand::NAME)).join("cache").join("office-bundle")
    } else {
        crate::app::app_dirs()?.cache().join("office-bundle")
    })
}

/// Unpacks the bundle on a background thread, so the window is not held up
/// while about 1.4 GB is read and written.
///
/// The first launch after an install does this work; later ones find the bundle
/// already out and return at once.
pub fn prewarm() {
    std::thread::Builder::new().name("office-bundle".into()).spawn(|| {
        let started = std::time::Instant::now();
        let ready = ensure().is_some();
        crate::office::diag(&format!(
            "office bundle {} in {:.1} s",
            if ready { "unpacked" } else { "missing" },
            started.elapsed().as_secs_f64()
        ));
    }).ok();
}

/// Held while the bundle is being unpacked, so a tab opened during the first
/// launch waits for that work instead of starting a second copy of it.
static UNPACKING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The unpacked bundle's folders, when it is out.
///
/// This never waits: the unpack runs on a background thread, and a caller on
/// the window's own thread asking for the bundle before it is ready must be
/// told "not yet" straight away. Waiting here is what froze the window for
/// minutes on the first launch after an install.
pub fn ready() -> Option<(PathBuf, PathBuf)> {
    let cache = cache_dir()?;
    let office = cache.join("onlyoffice");
    let webview = cache.join("webview2");
    if cache.join(".ready").is_file()
        && office.join("onlyoffice.html").is_file()
        && webview.join("msedgewebview2.exe").is_file()
    {
        return Some((office, webview));
    }
    None
}

/// Returns `(onlyoffice_root, webview2_root)` when a bundle is attached.
pub fn ensure() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let cache = cache_dir()?;
    let marker = cache.join(".ready");
    let office = cache.join("onlyoffice");
    let webview = cache.join("webview2");
    if let Some(found) = ready() {
        return Some(found);
    }

    // Only one unpack at a time: the first launch unpacks in the background
    // while the window is up, and a tab opened in that moment waits its turn.
    let _guard = UNPACKING.lock().ok()?;
    // The background unpack may have finished while this one waited.
    if marker.is_file() && office.join("onlyoffice.html").is_file() && webview.join("msedgewebview2.exe").is_file() {
        return Some((office, webview));
    }

    // 1) Legacy fallback: an external resource pack beside an older installed executable.
    let dir = exe.parent()?;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains("Office") && name.contains("资源包") && name.ends_with(".zst") {
                if let Ok(file) = File::open(entry.path())
                    && unpack(file, &cache).is_some()
                {
                    return Some((office, webview));
                }
            }
        }
    }

    // 2) Appended payload on the portable executable.
    let mut file = File::open(&exe).ok()?;
    let len = file.metadata().ok()?.len();
    if len < FOOTER { return None; }
    file.seek(SeekFrom::End(-(FOOTER as i64))).ok()?;
    let mut footer = [0u8; 32];
    file.read_exact(&mut footer).ok()?;
    if &footer[..16] != MAGIC { return None; }
    let offset = u64::from_le_bytes(footer[16..24].try_into().ok()?);
    let size = u64::from_le_bytes(footer[24..32].try_into().ok()?);
    if offset + size > len - FOOTER { return None; }
    file.seek(SeekFrom::Start(offset)).ok()?;
    if unpack(file.take(size), &cache).is_some() {
        Some((office, webview))
    } else {
        None
    }
}

/// Puts the editor's service worker where the editor looks for it.
///
/// The Word editor registers a service worker at `vendor/`, but the offline
/// bundle only carries the script under `vendor/sdkjs/common/serviceworker/`:
/// a Document Server installation copies it into place, and the offline bundle
/// never gets that step. Without the file the Word editor waits for its
/// document for ever and the tab shows "文件加载中…" over an empty page.
///
/// The copy is made when the bundle is unpacked and again at every start, so
/// an app that was installed before this was known still gets the file.
pub fn ensure_service_worker(office: &Path) -> bool {
    let Ok(entries) = fs::read_dir(office) else { return false };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() { continue; }
        let vendor = dir.join("vendor");
        let target = vendor.join("document_editor_service_worker.js");
        if target.is_file() { continue; }
        let source = vendor.join("sdkjs").join("common").join("serviceworker")
            .join("document_editor_service_worker.js");
        if source.is_file() && fs::copy(&source, &target).is_ok() {
            return true;
        }
    }
    false
}

fn unpack<R: Read>(src: R, cache: &Path) -> Option<()> {
    fs::create_dir_all(cache).ok()?;
    let zip_tmp = cache.join(".bundle.zip.part");
    {
        let mut out = File::create(&zip_tmp).ok()?;
        let mut decoder = zstd::stream::read::Decoder::new(src).ok()?;
        std::io::copy(&mut decoder, &mut out).ok()?;
    }
    {
        let zf = File::open(&zip_tmp).ok()?;
        let mut zip = zip::ZipArchive::new(zf).ok()?;
        for i in 0..zip.len() {
            let mut entry = match zip.by_index(i) { Ok(e) => e, Err(_) => continue };
            let rel = match entry.enclosed_name() { Some(p) => p.to_path_buf(), None => continue };
            let target = cache.join(rel);
            if entry.is_dir() {
                fs::create_dir_all(&target).ok();
            } else {
                if let Some(parent) = target.parent() { fs::create_dir_all(parent).ok(); }
                if let Ok(mut out) = File::create(&target) {
                    std::io::copy(&mut entry, &mut out).ok();
                }
            }
        }
    }
    let _ = fs::remove_file(&zip_tmp);
    let ok = cache.join("onlyoffice/onlyoffice.html").is_file()
        && cache.join("webview2/msedgewebview2.exe").is_file();
    if ok {
        fs::write(cache.join(".ready"), b"ready").ok();
        ensure_service_worker(&cache.join("onlyoffice"));
        Some(())
    } else { None }
}

/// Path of the executable's own bundle folder, when unpacked beside it.
pub fn beside(exe_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let office = exe_dir.join("onlyoffice");
    let webview = exe_dir.join("webview2");
    (office.join("onlyoffice.html").is_file() && webview.join("msedgewebview2.exe").is_file())
        .then_some((office, webview))
}

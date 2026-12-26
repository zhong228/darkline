//! The product's names and version (from where they're spelled: apps/desktop/src/brand.rs and
//! apps/desktop/Cargo.toml) as `SETUP_*` variables; the exe's icon, version
//! and manifest; and the app to install (`READER_SETUP_PAYLOAD`: the install folder, packed and
//! compressed here, `archive.rs` reads it). Without a payload the setup builds and installs
//! nothing: that build is the uninstaller the payload carries.

use std::io::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let read = |p: &str| {
        println!("cargo:rerun-if-changed={p}");
        std::fs::read_to_string(dir.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"))
    };
    let brand = read("../desktop/src/brand.rs");
    let constant = |name: &str| {
        let line = brand.lines().find(|l| l.starts_with(&format!("pub const {name}: &str = "))).unwrap_or_else(|| panic!("{name} in brand.rs"));
        line.split('"').nth(1).unwrap_or_else(|| panic!("{name} value")).to_string()
    };
    let desktop = read("../desktop/Cargo.toml");
    let version = desktop.lines().find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"')).expect("apps/desktop/Cargo.toml version").to_string();
    let name = constant("NAME");
    for (key, value) in [("NAME", name.clone()), ("ID", constant("BUNDLE_ID")), ("MAKER", constant("MAKER")), ("WEBSITE", constant("WEBSITE")), ("VERSION", version.clone())] {
        println!("cargo:rustc-env=SETUP_{key}={value}");
    }
    payload(&out);
    #[cfg(windows)]
    resources(&dir, &out, &name, &constant("MAKER"), &version);
}

/// `OUT_DIR/payload.bin` from `READER_SETUP_PAYLOAD` (empty without), its absolute path in
/// `target/<triple>/<profile>/setup-payload.path` for `scripts/release-windows.sh` to append,
/// and `SETUP_PAYLOAD_BYTES`, its files' size, for the progress bar.
///
/// `RDRPACK2` stores each file with its own compression method: already-compressed `.zst` assets
/// (the embedded Office bundle inside the app exe) are stored verbatim instead of being run
/// through zstd level 19 a second time, which would take ten minutes for no gain.
fn payload(out: &Path) {
    println!("cargo:rerun-if-env-changed=READER_SETUP_PAYLOAD");
    let packed = out.join("payload.bin");
    let Some(root) = std::env::var_os("READER_SETUP_PAYLOAD").filter(|v| !v.is_empty()).map(PathBuf::from) else {
        std::fs::write(&packed, b"").unwrap();
        println!("cargo:rustc-env=SETUP_PAYLOAD_BYTES=0");
        return;
    };
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    files.sort();
    let mut file = std::fs::File::create(&packed).unwrap();
    file.write_all(MAGIC).unwrap();
    let mut total = 0u64;
    for rel in &files {
        let path = root.join(rel);
        println!("cargo:rerun-if-changed={}", path.display());
        let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let name = rel.to_string_lossy().replace('\\', "/");
        let raw_size = data.len() as u64;
        // The app exe carries the already-zstd-compressed Office bundle as a trailing payload;
        // compressing it again at level 19 would take ~15 minutes for no meaningful gain.
        let has_office_payload = data.len() >= 32 && &data[data.len() - 32..data.len() - 16] == OFFICE_MAGIC;
        let stored = name.ends_with(".zst") || has_office_payload;
        let body = if stored {
            data
        } else {
            // zstd at its strongest with a 64 MiB window (the decoder's default limit is 128 MiB).
            let mut enc = zstd::stream::Encoder::new(Vec::new(), 19).unwrap();
            enc.long_distance_matching(true).unwrap();
            enc.window_log(26).unwrap();
            enc.multithread(std::thread::available_parallelism().map_or(1, |n| n.get() as u32)).unwrap();
            enc.write_all(&data).unwrap();
            enc.finish().unwrap()
        };
        file.write_all(&(name.len() as u32).to_le_bytes()).unwrap();
        file.write_all(name.as_bytes()).unwrap();
        file.write_all(&raw_size.to_le_bytes()).unwrap();
        file.write_all(&(body.len() as u64).to_le_bytes()).unwrap();
        file.write_all(&[if stored { 0u8 } else { 1u8 }]).unwrap();
        file.write_all(&body).unwrap();
        total += raw_size;
    }
    file.write_all(&0u32.to_le_bytes()).unwrap();
    drop(file);
    // `out` is `target/<triple>/<profile>/build/<pkg>-<hash>/out`; tell the release script where
    // the payload is so it can append it to the setup exe instead of embedding it as a static.
    let target = out.ancestors().nth(5).unwrap_or(out);
    std::fs::write(target.join("setup-payload.path"), packed.to_string_lossy().as_bytes()).unwrap();
    println!("cargo:rustc-env=SETUP_PAYLOAD_BYTES={total}");
}

/// Must match `archive::MAGIC_V2`.
const MAGIC: &[u8; 8] = b"RDRPACK2";
/// Footer written by `scripts/office-bundle.py` (`office/bundle.rs` MAGIC).
const OFFICE_MAGIC: &[u8; 16] = b"JIANJIOFFICEPAY2";

fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, files);
        } else {
            files.push(p.strip_prefix(root).unwrap().to_path_buf());
        }
    }
}

#[cfg(windows)]
fn resources(dir: &Path, out: &Path, name: &str, maker: &str, version: &str) {
    let icon = dir.join("../desktop/assets/icon/icon.ico");
    let manifest = dir.join("setup.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rerun-if-changed={}", icon.display());
    // rc.exe parses the .rc file using the ANSI code page, so absolute paths with
    // non-ASCII characters become mojibake. Copy the two resources into OUT_DIR and
    // reference them by relative name (embed_resource passes /I OUT_DIR as UTF-16).
    std::fs::copy(&icon, out.join("icon.ico")).unwrap();
    std::fs::copy(&manifest, out.join("setup.manifest")).unwrap();
    let numeric = version.split(['.', '-']).take(3).map(|p| p.parse::<u16>().unwrap_or(0).to_string()).chain(std::iter::repeat("0".into())).take(4).collect::<Vec<_>>().join(",");
    let script = format!(
        r#"#include <winver.h>
1 ICON "icon.ico"
1 24 "setup.manifest"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "{maker}"
      VALUE "FileDescription", "{name} Setup"
      VALUE "ProductName", "{name}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
    );
    let rc = out.join("setup.rc");
    std::fs::write(&rc, script).unwrap();
    embed_resource::compile(&rc, embed_resource::NONE).manifest_required().unwrap();
    // Run from the Downloads folder: the DLLs it imports come from System32 only, never one
    // planted beside it (tests/load_flags.rs).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}

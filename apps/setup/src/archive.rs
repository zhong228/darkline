//! The app's files as `build.rs` packed them.
//!
//! `RDRPACK2`: `MAGIC2`, then each file as its path's length (u32), its path (UTF-8,
//! `/`-separated, relative), its uncompressed size (u64), its stored size (u64), its method
//! (`0` = stored raw, `1` = zstd compressed), and its bytes, then a zero length. Streamed out as
//! it's read. `RDRPACK1` (one zstd stream over the whole archive) stays readable for older setups.

use std::io::{BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};

const MAGIC_V1: &[u8; 8] = b"RDRPACK1";
const MAGIC_V2: &[u8; 8] = b"RDRPACK2";
const DAMAGED: &str = "the app in this setup is damaged";

/// Writes the files in `packed` under `to`, calling `progress` with the bytes written so far.
pub fn unpack<R: Read>(packed: R, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut src = BufReader::new(packed);
    let mut magic = [0u8; 8];
    src.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if &magic == MAGIC_V2 {
        return unpack_v2(src, to, progress);
    }
    // V1's magic is inside the zstd stream, so let the decoder check it.
    let _ = magic;
    let mut rest = Vec::new();
    src.read_to_end(&mut rest).map_err(|e| e.to_string())?;
    let mut all = Vec::with_capacity(8 + rest.len());
    all.extend_from_slice(&magic);
    all.extend_from_slice(&rest);
    unpack_v1(&all[..], to, progress)
}

fn unpack_v1(packed: &[u8], to: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut z = zstd::stream::read::Decoder::with_buffer(packed).map_err(|e| e.to_string())?;
    z.window_log_max(27).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 8];
    z.read_exact(&mut magic).map_err(|e| format!("v1 magic: {e}"))?;
    if &magic != MAGIC_V1 {
        return Err(DAMAGED.into());
    }
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let mut len = [0u8; 4];
        z.read_exact(&mut len).map_err(|e| format!("v1 entry len: {e}"))?;
        let len = u32::from_le_bytes(len) as usize;
        if len == 0 {
            return Ok(());
        }
        let mut name = vec![0u8; len];
        z.read_exact(&mut name).map_err(|e| e.to_string())?;
        let name = String::from_utf8(name).map_err(|_| DAMAGED.to_string())?;
        let path = to.join(relative(&name).ok_or(DAMAGED)?);
        let mut size = [0u8; 8];
        z.read_exact(&mut size).map_err(|e| e.to_string())?;
        let left = u64::from_le_bytes(size);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let mut file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        copy_exact(&mut z, &mut file, left, &mut done, progress, &mut buf, &path)?;
    }
}

fn unpack_v2<R: Read>(mut src: R, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let mut len = [0u8; 4];
        src.read_exact(&mut len).map_err(|e| e.to_string())?;
        let len = u32::from_le_bytes(len) as usize;
        if len == 0 {
            return Ok(());
        }
        let mut name_bytes = vec![0u8; len];
        src.read_exact(&mut name_bytes).map_err(|e| e.to_string())?;
        let name = String::from_utf8(name_bytes).map_err(|_| DAMAGED.to_string())?;
        let path = to.join(relative(&name).ok_or(DAMAGED)?);
        let mut raw_size = [0u8; 8];
        src.read_exact(&mut raw_size).map_err(|e| e.to_string())?;
        let raw_size = u64::from_le_bytes(raw_size);
        let mut stored_size = [0u8; 8];
        src.read_exact(&mut stored_size).map_err(|e| e.to_string())?;
        let stored_size = u64::from_le_bytes(stored_size);
        let mut method = [0u8; 1];
        src.read_exact(&mut method).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let mut file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        match method[0] {
            0 => {
                if stored_size != raw_size {
                    return Err(DAMAGED.into());
                }
                copy_exact(&mut src, &mut file, raw_size, &mut done, progress, &mut buf, &path)?;
            }
            1 => {
                let mut body = vec![0u8; stored_size as usize];
                src.read_exact(&mut body).map_err(|e| e.to_string())?;
                let mut z = zstd::stream::read::Decoder::with_buffer(&body[..]).map_err(|e| e.to_string())?;
                z.window_log_max(27).map_err(|e| e.to_string())?;
                copy_exact(&mut z, &mut file, raw_size, &mut done, progress, &mut buf, &path)?;
            }
            _ => return Err(DAMAGED.into()),
        }
    }
}

fn copy_exact<R: Read>(src: &mut R, dst: &mut impl Write, mut left: u64, done: &mut u64, progress: &mut dyn FnMut(u64), buf: &mut [u8], path: &Path) -> Result<(), String> {
    while left > 0 {
        let n = (left as usize).min(buf.len());
        src.read_exact(&mut buf[..n]).map_err(|e| format!("{}: copy {e}", path.display()))?;
        dst.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", path.display()))?;
        left -= n as u64;
        *done += n as u64;
        progress(*done);
    }
    Ok(())
}

/// A packed path as a relative path that stays inside the folder it's written to: no root, no
/// drive, no `..`.
fn relative(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(name.replace('/', "\\"));
    p.components().all(|c| matches!(c, Component::Normal(_))).then_some(p).filter(|p| p.components().next().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v2_entry(name: &str, raw: &[u8], method: u8) -> Vec<u8> {
        let body = if method == 0 {
            raw.to_vec()
        } else {
            zstd::stream::encode_all(raw, 1).unwrap()
        };
        let mut out = Vec::new();
        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(raw.len() as u64).to_le_bytes());
        out.extend_from_slice(&(body.len() as u64).to_le_bytes());
        out.push(method);
        out.extend_from_slice(&body);
        out
    }

    /// Both stored and zstd-compressed entries unpack to the exact original bytes.
    #[test]
    fn v2_unpacks_stored_and_compressed_files() {
        let raw = vec![b'A'; 64 * 1024];
        let mut packed = MAGIC_V2.to_vec();
        packed.extend_from_slice(&v2_entry("plain.bin", &raw, 0));
        packed.extend_from_slice(&v2_entry("bin/compressed.bin", &raw, 1));
        packed.extend_from_slice(&0u32.to_le_bytes());
        let dir = std::env::temp_dir().join(format!("rdrpack2-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut total = 0;
        unpack(&packed[..], &dir, &mut |done| total = done).unwrap();
        assert_eq!(std::fs::read(dir.join("plain.bin")).unwrap(), raw);
        assert_eq!(std::fs::read(dir.join("bin/compressed.bin")).unwrap(), raw);
        assert_eq!(total, 128 * 1024);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The legacy single-zstd-stream archive is still readable.
    #[test]
    fn v1_unpacks_legacy_archives() {
        let raw = vec![b'B'; 4096];
        let mut inner = MAGIC_V1.to_vec();
        inner.extend_from_slice(&5u32.to_le_bytes());
        inner.extend_from_slice(b"a.bin");
        inner.extend_from_slice(&(raw.len() as u64).to_le_bytes());
        inner.extend_from_slice(&raw);
        inner.extend_from_slice(&0u32.to_le_bytes());
        let packed = zstd::stream::encode_all(&inner[..], 1).unwrap();
        let dir = std::env::temp_dir().join(format!("rdrpack1-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        unpack(&packed[..], &dir, &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(dir.join("a.bin")).unwrap(), raw);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A packed path never leaves the install folder.
    #[test]
    fn packed_paths_stay_inside_the_install_folder() {
        for bad in ["../evil.exe", "a/../../evil.exe", "/evil.exe", "C:/evil.exe", "C:evil.exe", "\\\\server\\share\\x", ""] {
            assert_eq!(relative(bad), None, "{bad}");
        }
        assert_eq!(relative("bin/cli.exe"), Some(std::path::PathBuf::from("bin\\cli.exe")));
    }
}

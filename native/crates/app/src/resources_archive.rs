//! Resolves bundled app resources from either a loose `resources/app` directory or a single
//! `resources.zip` archive next to `LiteEdit.exe`, extracting the archive once into a fingerprinted
//! per-user cache directory (`%LOCALAPPDATA%\LiteEdit\resources\<hash>\resources\app`).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, bail};
use flate2::read::DeflateDecoder;

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const CDH_SIGNATURE: u32 = 0x0201_4b50;
const LFH_SIGNATURE: u32 = 0x0403_4b50;
const MAX_EOCD_SCAN: usize = 65_557;
const SAMPLE_BYTES: usize = 65_536;

/// Returns `<exe_dir>/resources/app` if present, or extracts `<exe_dir>/resources.zip` once into
/// the cache directory and returns `<cache>/<hash>/resources/app`.
pub fn resolve_bundled_app(exe_dir: &Path) -> Option<PathBuf> {
    let loose = exe_dir.join(crate::product::BUNDLED_APP);
    if loose.join("product.json").is_file() {
        return Some(loose);
    }
    let zip_path = exe_dir.join("resources.zip");
    if !zip_path.is_file() {
        return None;
    }
    match ensure_extracted(&zip_path) {
        Ok(app_root) => Some(app_root),
        Err(err) => {
            eprintln!("LiteEdit: failed to extract {}: {err:#}", zip_path.display());
            None
        }
    }
}

fn cache_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("LiteEdit").join("resources");
    }
    #[cfg(not(target_os = "windows"))]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".cache").join("liteedit").join("resources");
    }
    std::env::temp_dir().join("LiteEdit-resources")
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn fingerprint_zip(zip_path: &Path) -> anyhow::Result<String> {
    use std::io::{Seek, SeekFrom};

    let meta = std::fs::metadata(zip_path).with_context(|| format!("stat {}", zip_path.display()))?;
    let len = meta.len();
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());

    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fnv1a_update(hash, &len.to_le_bytes());
    hash = fnv1a_update(hash, &mtime_nanos.to_le_bytes());

    let mut file = std::fs::File::open(zip_path).with_context(|| format!("open {}", zip_path.display()))?;
    let mut buf = vec![0u8; SAMPLE_BYTES.min(len as usize)];
    if !buf.is_empty() {
        file.read_exact(&mut buf)?;
        hash = fnv1a_update(hash, &buf);
    }
    if len > SAMPLE_BYTES as u64 {
        let tail_len = SAMPLE_BYTES.min((len - SAMPLE_BYTES as u64) as usize);
        file.seek(SeekFrom::End(-(tail_len as i64)))?;
        let mut tail = vec![0u8; tail_len];
        file.read_exact(&mut tail)?;
        hash = fnv1a_update(hash, &tail);
    }
    Ok(format!("{hash:016x}"))
}

fn ensure_extracted(zip_path: &Path) -> anyhow::Result<PathBuf> {
    let fingerprint = fingerprint_zip(zip_path)?;
    let root = cache_root();
    let entry_dir = root.join(&fingerprint);
    let ready = entry_dir.join(".ready");
    let app_root = entry_dir.join(crate::product::BUNDLED_APP);
    if ready.is_file() && app_root.join("product.json").is_file() {
        return Ok(app_root);
    }

    std::fs::create_dir_all(&root).with_context(|| format!("create {}", root.display()))?;
    let temp_dir = root.join(format!("{fingerprint}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    let temp_app = temp_dir.join(crate::product::BUNDLED_APP);
    std::fs::create_dir_all(&temp_app).with_context(|| format!("create {}", temp_app.display()))?;

    let data = std::fs::read(zip_path).with_context(|| format!("read {}", zip_path.display()))?;
    if let Err(err) = extract_zip(&data, &temp_app) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err(err);
    }
    std::fs::write(temp_dir.join(".ready"), b"ok")?;

    if entry_dir.exists() && !ready.is_file() {
        let _ = std::fs::remove_dir_all(&entry_dir);
    }
    if let Err(rename_err) = std::fs::rename(&temp_dir, &entry_dir) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        if !(ready.is_file() && app_root.join("product.json").is_file()) {
            return Err(rename_err).with_context(|| format!("commit cache dir {}", entry_dir.display()));
        }
    }

    // Best-effort cleanup of stale extracted versions.
    if let Ok(siblings) = std::fs::read_dir(&root) {
        for sibling in siblings.flatten() {
            let name = sibling.file_name();
            let name = name.to_string_lossy();
            if name != fingerprint && name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit()) {
                let _ = std::fs::remove_dir_all(sibling.path());
            }
        }
    }
    Ok(app_root)
}

fn read_u16(data: &[u8], offset: usize) -> anyhow::Result<u16> {
    let bytes: [u8; 2] = data.get(offset..offset + 2).context("truncated u16")?.try_into()?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32(data: &[u8], offset: usize) -> anyhow::Result<u32> {
    let bytes: [u8; 4] = data.get(offset..offset + 4).context("truncated u32")?.try_into()?;
    Ok(u32::from_le_bytes(bytes))
}

fn sanitize_zip_path(raw: &str) -> anyhow::Result<Option<PathBuf>> {
    let normalized = raw.replace('\\', "/");
    if normalized.is_empty() || normalized.ends_with('/') {
        return Ok(None);
    }
    if normalized.starts_with('/') || normalized.contains(':') {
        bail!("unsafe zip entry path: {raw:?}");
    }
    let mut out = PathBuf::new();
    for component in normalized.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        if component == ".." {
            bail!("zip-slip entry path: {raw:?}");
        }
        out.push(component);
    }
    if out.as_os_str().is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

pub(crate) fn extract_zip(data: &[u8], dest: &Path) -> anyhow::Result<()> {
    if data.len() < 22 {
        bail!("zip archive too small");
    }
    let search_start = data.len().saturating_sub(MAX_EOCD_SCAN);
    let mut eocd_pos = None;
    for pos in (search_start..=data.len() - 22).rev() {
        if read_u32(data, pos)? == EOCD_SIGNATURE {
            eocd_pos = Some(pos);
            break;
        }
    }
    let eocd = eocd_pos.context("zip end-of-central-directory not found")?;
    let entry_count = usize::from(read_u16(data, eocd + 10)?);
    let cd_size = read_u32(data, eocd + 12)? as usize;
    let cd_offset = read_u32(data, eocd + 16)? as usize;
    let cd_end = cd_offset.checked_add(cd_size).context("central directory overflow")?;
    if cd_end > data.len() {
        bail!("central directory exceeds archive size");
    }

    let mut pos = cd_offset;
    for _ in 0..entry_count {
        if read_u32(data, pos)? != CDH_SIGNATURE {
            bail!("invalid central directory header signature at {pos}");
        }
        let method = read_u16(data, pos + 10)?;
        let compressed_size = read_u32(data, pos + 20)? as usize;
        let uncompressed_size = read_u32(data, pos + 24)? as usize;
        let name_len = usize::from(read_u16(data, pos + 28)?);
        let extra_len = usize::from(read_u16(data, pos + 30)?);
        let comment_len = usize::from(read_u16(data, pos + 32)?);
        let local_offset = read_u32(data, pos + 42)? as usize;

        let name_start = pos + 46;
        let name_end = name_start.checked_add(name_len).context("entry name overflow")?;
        let name_bytes = data.get(name_start..name_end).context("truncated entry name")?;
        let name = std::str::from_utf8(name_bytes).context("non-UTF-8 zip entry name")?;

        pos = name_end
            .checked_add(extra_len)
            .and_then(|p| p.checked_add(comment_len))
            .context("central directory entry overflow")?;

        let Some(rel_path) = sanitize_zip_path(name)? else { continue };

        if read_u32(data, local_offset)? != LFH_SIGNATURE {
            bail!("invalid local file header signature for {name:?}");
        }
        let lf_name_len = usize::from(read_u16(data, local_offset + 26)?);
        let lf_extra_len = usize::from(read_u16(data, local_offset + 28)?);
        let data_start = local_offset
            .checked_add(30)
            .and_then(|p| p.checked_add(lf_name_len))
            .and_then(|p| p.checked_add(lf_extra_len))
            .context("local header overflow")?;
        let data_end = data_start.checked_add(compressed_size).context("compressed data overflow")?;
        let compressed = data.get(data_start..data_end).context("truncated entry payload")?;

        let target = dest.join(rel_path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        match method {
            0 => std::fs::write(&target, compressed).with_context(|| format!("write {}", target.display()))?,
            8 => {
                let mut out = Vec::with_capacity(uncompressed_size);
                DeflateDecoder::new(compressed)
                    .read_to_end(&mut out)
                    .with_context(|| format!("inflate {name:?}"))?;
                std::fs::write(&target, out).with_context(|| format!("write {}", target.display()))?;
            }
            other => bail!("unsupported zip compression method {other} for {name:?}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    fn build_zip(entries: &[(&str, &[u8], u16)]) -> Vec<u8> {
        let mut archive = Vec::new();
        let mut cd = Vec::new();
        for &(name, raw, method) in entries {
            let payload = match method {
                0 => raw.to_vec(),
                8 => {
                    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                    enc.write_all(raw).unwrap();
                    enc.finish().unwrap()
                }
                _ => panic!("unsupported test method"),
            };
            let local_offset = archive.len() as u32;
            archive.extend_from_slice(&LFH_SIGNATURE.to_le_bytes());
            archive.extend_from_slice(&20u16.to_le_bytes());
            archive.extend_from_slice(&0u16.to_le_bytes());
            archive.extend_from_slice(&method.to_le_bytes());
            archive.extend_from_slice(&0u32.to_le_bytes());
            archive.extend_from_slice(&0u32.to_le_bytes());
            archive.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            archive.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            archive.extend_from_slice(&(name.len() as u16).to_le_bytes());
            archive.extend_from_slice(&0u16.to_le_bytes());
            archive.extend_from_slice(name.as_bytes());
            archive.extend_from_slice(&payload);

            cd.extend_from_slice(&CDH_SIGNATURE.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_offset.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_offset = archive.len() as u32;
        let cd_size = cd.len() as u32;
        archive.extend_from_slice(&cd);
        archive.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        archive.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        archive.extend_from_slice(&cd_size.to_le_bytes());
        archive.extend_from_slice(&cd_offset.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive
    }

    #[test]
    fn extracts_stored_and_deflated_entries() {
        let dir = std::env::temp_dir().join(format!("liteedit-zip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let zip = build_zip(&[
            ("product.json", br#"{"nameShort":"LiteEdit"}"#, 0),
            ("nested\\sub/hello.txt", b"hello deflated world hello deflated world", 8),
            ("empty-dir/", b"", 0),
        ]);
        extract_zip(&zip, &dir).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("product.json")).unwrap(), r#"{"nameShort":"LiteEdit"}"#);
        assert_eq!(std::fs::read_to_string(dir.join("nested/sub/hello.txt")).unwrap(), "hello deflated world hello deflated world");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_zip_slip_and_absolute_paths() {
        let dir = std::env::temp_dir().join(format!("liteedit-zip-slip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for bad in ["../escape.txt", "a/../../escape.txt", "/abs.txt", "C:/evil.txt"] {
            let zip = build_zip(&[(bad, b"nope", 0)]);
            assert!(extract_zip(&zip, &dir).is_err(), "expected error for {bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

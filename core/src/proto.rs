use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// ALPN for connectivity ping / echo.
pub const ECHO_ALPN: &[u8] = b"transfile/echo/1";
/// ALPN for file transfer.
pub const FILE_ALPN: &[u8] = b"transfile/file/1";
/// ALPN for chat messages.
pub const CHAT_ALPN: &[u8] = b"transfile/chat/1";
/// ALPN for shared directory listing.
pub const DIR_ALPN: &[u8] = b"transfile/dir/1";
/// ALPN for downloading files from shared directory.
pub const DOWNLOAD_ALPN: &[u8] = b"transfile/download/1";

/// Write the file-transfer header: [u32 name_len BE][name][u64 size BE].
pub async fn write_header<W: AsyncWrite + Unpin>(
    w: &mut W,
    name: &str,
    size: u64,
) -> io::Result<()> {
    let nb = name.as_bytes();
    w.write_all(&(nb.len() as u32).to_be_bytes()).await?;
    w.write_all(nb).await?;
    w.write_all(&size.to_be_bytes()).await?;
    Ok(())
}

/// Read the file-transfer header, returning (name, size).
pub async fn read_header<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<(String, u64)> {
    let mut b4 = [0u8; 4];
    r.read_exact(&mut b4).await?;
    let nlen = u32::from_be_bytes(b4) as usize;
    if nlen > 4096 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "filename too long",
        ));
    }
    let mut nbuf = vec![0u8; nlen];
    r.read_exact(&mut nbuf).await?;
    let name = String::from_utf8(nbuf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut b8 = [0u8; 8];
    r.read_exact(&mut b8).await?;
    let size = u64::from_be_bytes(b8);
    Ok((name, size))
}

/// Sanitize a remote-supplied filename to a single safe component.
pub fn safe_name(name: &str) -> String {
    Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("received.bin")
        .to_string()
}

/// Sanitize a remote-supplied path into a safe relative path, preserving
/// directory structure while stripping any `..`, root, or prefix components.
pub fn safe_rel_path(name: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in Path::new(name).components() {
        if let std::path::Component::Normal(s) = comp {
            out.push(s);
        }
    }
    if out.as_os_str().is_empty() {
        out.push("received.bin");
    }
    out
}

// ---------- CRC32 (IEEE 802.3) ----------
static CRC_TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();

fn crc_table() -> &'static [u32; 256] {
    CRC_TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB88320 } else { c >> 1 };
            }
            *slot = c;
        }
        table
    })
}

/// Continue a CRC32 computation with additional bytes.
pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
    let table = crc_table();
    let mut crc = crc ^ 0xFFFF_FFFF;
    for &b in data {
        let idx = ((crc ^ b as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ table[idx];
    }
    crc ^ 0xFFFF_FFFF
}

pub fn crc32_of(data: &[u8]) -> u32 {
    crc32_update(0, data)
}

// ---------- shared directory data types ----------

/// A single entry in a shared directory listing.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: u64,
}

/// Request to list a directory: `path` is the relative path within the shared dir.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DirListRequest {
    pub path: String,
}

/// Response to a directory listing request.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DirListResponse {
    pub entries: Vec<DirEntry>,
    pub error: Option<String>,
}

/// Request to download a file from a shared directory.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DownloadRequest {
    pub path: String,
}

/// Walk a directory and produce `DirEntry` list for a given relative path.
/// `shared_root` is the absolute path of the shared directory root.
/// `rel_path` is the relative path from `shared_root` (empty = root).
pub fn list_directory(shared_root: &Path, rel_path: &str) -> DirListResponse {
    let target = if rel_path.is_empty() {
        shared_root.to_path_buf()
    } else {
        let safe = safe_rel_path(rel_path);
        shared_root.join(safe)
    };
    if !target.exists() {
        return DirListResponse {
            entries: Vec::new(),
            error: Some(format!("path not found: {rel_path}")),
        };
    }
    if !target.is_dir() {
        return DirListResponse {
            entries: Vec::new(),
            error: Some(format!("not a directory: {rel_path}")),
        };
    }
    let mut entries = Vec::new();
    let read_dir = match std::fs::read_dir(&target) {
        Ok(rd) => rd,
        Err(e) => return DirListResponse {
            entries: Vec::new(),
            error: Some(format!("cannot read directory: {e}")),
        },
    };
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let meta = match entry.metadata() {
            Ok(m) => m,
            _ => continue,
        };
        let modified = meta.modified()
            .unwrap_or(SystemTime::UNIX_EPOCH)
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        entries.push(DirEntry {
            name,
            is_dir: meta.is_dir(),
            size: if meta.is_file() { meta.len() } else { 0 },
            modified,
        });
    }
    entries.sort_by(|a, b| {
        if a.is_dir != b.is_dir {
            b.is_dir.cmp(&a.is_dir)
        } else {
            a.name.cmp(&b.name)
        }
    });
    DirListResponse {
        entries,
        error: None,
    }
}

/// Validate that a relative path within the shared root does not escape via `..`.
/// Returns the canonicalized path if valid.
pub fn resolve_shared_path(shared_root: &Path, rel_path: &str) -> Option<PathBuf> {
    let safe = safe_rel_path(rel_path);
    let candidate = shared_root.join(&safe);
    let canonical = std::fs::canonicalize(&candidate).ok()?;
    let root_canonical = std::fs::canonicalize(shared_root).ok()?;
    if canonical.starts_with(&root_canonical) {
        Some(canonical)
    } else {
        None
    }
}

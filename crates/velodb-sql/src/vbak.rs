use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use velodb_core::i18n::tr;
use velodb_core::tf;

pub const VBAK_MAGIC: &[u8; 5] = b"VBAK\x01";
const MAX_MANIFEST_BYTES: usize = 32 * 1024 * 1024;
const MAX_TABLE_SQL_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VbakTableEntry {
    pub schema: String,
    pub table: String,
    pub row_count: usize,
    pub compressed_len: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VbakManifest {
    pub format_version: u32,
    pub driver: String,
    pub database: String,
    pub created_at: String,
    pub tables: Vec<VbakTableEntry>,
}

#[derive(Debug, Clone)]
pub struct VbakTablePayload {
    pub schema: String,
    pub table: String,
    pub row_count: usize,
    pub sql: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn gzip_compress(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data).map_err(|e| {
        tf!(
            "压缩备份块失败：{e}",
            "Failed to compress backup chunk: {e}"
        )
    })?;
    enc.finish().map_err(|e| {
        tf!(
            "完成备份块压缩失败：{e}",
            "Failed to finish backup compression: {e}"
        )
    })
}

fn gzip_decompress(data: &[u8]) -> Result<String, String> {
    let dec = GzDecoder::new(data);
    let mut limited = dec.take((MAX_TABLE_SQL_BYTES as u64) + 1);
    let mut bytes = Vec::new();
    limited.read_to_end(&mut bytes).map_err(|e| {
        tf!(
            "解压备份块失败：{e}",
            "Failed to decompress backup chunk: {e}"
        )
    })?;
    if bytes.len() > MAX_TABLE_SQL_BYTES {
        return Err(tr(
            "单表备份解压后超出安全大小限制（256 MiB），已拒绝加载",
            "Decompressed table backup exceeds safety limit (256 MiB)",
        )
        .into());
    }
    String::from_utf8(bytes).map_err(|e| {
        tf!(
            "备份块不是有效的 UTF-8 SQL：{e}",
            "Backup chunk is not valid UTF-8 SQL: {e}"
        )
    })
}

/// Writes a `.vbak` archive containing a JSON manifest and per-table gzip-compressed SQL chunks
/// with SHA-256 integrity digests.
pub fn write_vbak_archive(
    path: &Path,
    driver: &str,
    database: &str,
    payloads: &[VbakTablePayload],
) -> Result<VbakManifest, String> {
    let mut compressed_chunks: Vec<Vec<u8>> = Vec::with_capacity(payloads.len());
    let mut entries: Vec<VbakTableEntry> = Vec::with_capacity(payloads.len());

    for p in payloads {
        let raw_bytes = p.sql.as_bytes();
        let digest = sha256_hex(raw_bytes);
        let compressed = gzip_compress(raw_bytes)?;
        entries.push(VbakTableEntry {
            schema: p.schema.clone(),
            table: p.table.clone(),
            row_count: p.row_count,
            compressed_len: compressed.len(),
            sha256: digest,
        });
        compressed_chunks.push(compressed);
    }

    let manifest = VbakManifest {
        format_version: 1,
        driver: driver.to_string(),
        database: database.to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
        tables: entries,
    };
    let manifest_json = serde_json::to_vec(&manifest).map_err(|e| {
        tf!(
            "序列化备份清单失败：{e}",
            "Failed to serialize backup manifest: {e}"
        )
    })?;
    if manifest_json.len() > MAX_MANIFEST_BYTES {
        return Err(tr(".vbak 清单超过大小上限", ".vbak manifest exceeds maximum size").into());
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = path.with_extension(format!("vbak.{}.{}.tmp", std::process::id(), nanos));
    let write_res: Result<(), String> = (|| {
        let mut file = std::fs::File::create(&tmp_path).map_err(|e| {
            tf!(
                "创建 .vbak 临时文件失败：{e}",
                "Failed to create temporary .vbak file: {e}"
            )
        })?;
        file.write_all(VBAK_MAGIC)
            .and_then(|_| file.write_all(&(manifest_json.len() as u32).to_le_bytes()))
            .and_then(|_| file.write_all(&manifest_json))
            .map_err(|e| {
                tf!(
                    "写入 .vbak 清单失败：{e}",
                    "Failed to write .vbak manifest: {e}"
                )
            })?;

        for chunk in compressed_chunks {
            file.write_all(&chunk).map_err(|e| {
                tf!(
                    "写入 .vbak 数据块失败：{e}",
                    "Failed to write .vbak chunk: {e}"
                )
            })?;
        }
        file.flush().map_err(|e| {
            tf!(
                "刷新 .vbak 文件失败：{e}",
                "Failed to flush .vbak file: {e}"
            )
        })
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    std::fs::rename(&tmp_path, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        tf!(
            "保存 .vbak 文件失败：{e}",
            "Failed to finalize .vbak file: {e}"
        )
    })?;
    Ok(manifest)
}

fn read_manifest_and_offset(file: &mut std::fs::File) -> Result<VbakManifest, String> {
    let mut magic = [0u8; 5];
    file.read_exact(&mut magic)
        .map_err(|e| tf!("读取 .vbak 头失败：{e}", "Failed to read .vbak header: {e}"))?;
    if &magic != VBAK_MAGIC {
        return Err(tr(
            "无效的 .vbak 备份文件格式",
            "Invalid .vbak backup container header",
        )
        .into());
    }
    let mut len_buf = [0u8; 4];
    file.read_exact(&mut len_buf).map_err(|e| {
        tf!(
            "读取 .vbak 清单长度失败：{e}",
            "Failed to read manifest length: {e}"
        )
    })?;
    let manifest_len = u32::from_le_bytes(len_buf) as usize;
    if manifest_len == 0 || manifest_len > MAX_MANIFEST_BYTES {
        return Err(tr(".vbak 清单长度异常", "Invalid .vbak manifest size").into());
    }
    let mut manifest_bytes = vec![0u8; manifest_len];
    file.read_exact(&mut manifest_bytes).map_err(|e| {
        tf!(
            "读取 .vbak 清单失败：{e}",
            "Failed to read .vbak manifest: {e}"
        )
    })?;
    let manifest: VbakManifest = serde_json::from_slice(&manifest_bytes).map_err(|e| {
        tf!(
            "解析 .vbak 清单失败：{e}",
            "Failed to parse .vbak manifest: {e}"
        )
    })?;
    if manifest.format_version != 1 {
        return Err(tf!(
            "不支持的 .vbak 格式版本：{}",
            "Unsupported .vbak format version: {}",
            manifest.format_version
        ));
    }
    Ok(manifest)
}

pub fn read_vbak_manifest(path: &Path) -> Result<VbakManifest, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| tf!("打开 .vbak 文件失败：{e}", "Failed to open .vbak file: {e}"))?;
    read_manifest_and_offset(&mut file)
}

/// Extracts and verifies SQL from a `.vbak` archive. Pass `selected_tables = Some(&[...])`
/// to extract only specific table names, or `None` for the entire archive.
pub fn extract_vbak_sql(
    path: &Path,
    selected_tables: Option<&[String]>,
) -> Result<(VbakManifest, String), String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| tf!("打开 .vbak 文件失败：{e}", "Failed to open .vbak file: {e}"))?;
    let file_len = file
        .metadata()
        .map_err(|e| tf!("读取 .vbak 文件大小失败：{e}", "Failed to stat .vbak file: {e}"))?
        .len();
    let manifest = read_manifest_and_offset(&mut file)?;
    let mut out = String::new();
    for entry in &manifest.tables {
        let pos = file.stream_position().unwrap_or(file_len);
        let remaining = file_len.saturating_sub(pos);
        let chunk_len_u64 = entry.compressed_len as u64;
        if chunk_len_u64 > remaining || entry.compressed_len > MAX_TABLE_SQL_BYTES {
            return Err(tf!(
                "表 {} 备份块长度异常（{} 字节，文件剩余 {} 字节）",
                "Invalid backup chunk length for {} ({} bytes, {} bytes remaining)",
                entry.table,
                entry.compressed_len,
                remaining
            ));
        }
        let wanted = selected_tables.is_none_or(|list| {
            list.iter()
                .any(|t| t == &entry.table || t == &format!("{}.{}", entry.schema, entry.table))
        });
        if !wanted {
            file.seek(SeekFrom::Current(entry.compressed_len as i64))
                .map_err(|e| {
                    tf!(
                        "跳过表 {} 备份块失败：{e}",
                        "Failed to seek past chunk for {}: {e}",
                        entry.table
                    )
                })?;
            continue;
        }
        let mut buf = vec![0u8; entry.compressed_len];
        file.read_exact(&mut buf).map_err(|e| {
            tf!(
                "读取表 {} 备份块失败：{e}",
                "Failed to read backup chunk for {}: {e}",
                entry.table
            )
        })?;
        let sql = gzip_decompress(&buf)?;
        let actual_hash = sha256_hex(sql.as_bytes());
        if actual_hash != entry.sha256 {
            return Err(tf!(
                "表 {} 备份校验失败（SHA-256 不匹配，文件可能已损坏）",
                "Backup checksum mismatch for table {} (file may be corrupted)",
                entry.table
            ));
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&sql);
    }
    Ok((manifest, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vbak_roundtrip_verifies_sha256_and_supports_partial_table_extraction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snapshot.vbak");
        let payloads = vec![
            VbakTablePayload {
                schema: "public".into(),
                table: "users".into(),
                row_count: 2,
                sql: "CREATE TABLE users (id INT);\nINSERT INTO users VALUES (1), (2);\n".into(),
            },
            VbakTablePayload {
                schema: "public".into(),
                table: "orders".into(),
                row_count: 1,
                sql: "CREATE TABLE orders (id INT);\nINSERT INTO orders VALUES (99);\n".into(),
            },
        ];

        let written = write_vbak_archive(&path, "postgres", "shop", &payloads).unwrap();
        assert_eq!(written.tables.len(), 2);

        let manifest = read_vbak_manifest(&path).unwrap();
        assert_eq!(manifest.database, "shop");
        assert_eq!(manifest.tables[0].row_count, 2);

        let (_, all_sql) = extract_vbak_sql(&path, None).unwrap();
        assert!(all_sql.contains("INSERT INTO users"));
        assert!(all_sql.contains("INSERT INTO orders"));

        let (_, only_orders) = extract_vbak_sql(&path, Some(&["orders".to_string()])).unwrap();
        assert!(!only_orders.contains("INSERT INTO users"));
        assert!(only_orders.contains("INSERT INTO orders"));
    }
}

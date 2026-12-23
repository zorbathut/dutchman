//! Disposable Parts library picture, matching SolidCraft 0.51's thumbnail/2 cache.
// The plugin build keeps the cache format code but never renders, so it leaves some of it unused.
#![cfg_attr(target_family = "wasm", allow(dead_code, unused_imports))]
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::process::Stdio;
use std::time::Duration;

use dutchman_core::time::Instant;

use sha2::{Digest, Sha256};

use crate::{Report, Severity, SolidCraftVersion, SolidCraftWriter, Verification};

const MAX_PNG: usize = 512 << 10;
const MAX_DOCUMENT: u64 = 16 << 20;

fn supported(version: SolidCraftVersion) -> bool {
    version >= SolidCraftVersion::from_minor(0, 51)
}

fn key(document: &[u8], png: &[u8]) -> Result<Vec<u8>, String> {
    // Same header check as solidcraft_format::container::Thumbnail::valid.
    if png.len() > MAX_PNG
        || png.get(..16) != Some(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || png.get(16..20) != Some(512_u32.to_be_bytes().as_slice())
        || png.get(20..24) != Some(384_u32.to_be_bytes().as_slice())
    {
        return Err("render did not produce a 512 by 384 PNG within 512 KiB".into());
    }
    // serde_json's default map sorts keys: app, document, format, payload; compact UTF-8.
    serde_json::to_vec(&serde_json::json!({
        "app": env!("CARGO_PKG_VERSION"),
        "document": crate::container::hex(&Sha256::digest(document)),
        "format": "solidcraft-thumbnail/2",
        "payload": crate::container::hex(&Sha256::digest(png)),
    }))
    .map_err(|e| e.to_string())
}

fn add(bytes: &[u8], png: &[u8]) -> Result<Vec<u8>, String> {
    let mut source = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut document = Vec::new();
    {
        let file = source.by_name("document.json").map_err(|e| e.to_string())?;
        if file.size() > MAX_DOCUMENT {
            return Err("document exceeds the picture cache limit".into());
        }
        file.take(MAX_DOCUMENT + 1)
            .read_to_end(&mut document)
            .map_err(|e| e.to_string())?;
    }
    if document.len() as u64 > MAX_DOCUMENT {
        return Err("document exceeds the picture cache limit".into());
    }
    let metadata = key(&document, png)?;
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..source.len() {
        let file = source.by_index(index).map_err(|e| e.to_string())?;
        let cached = matches!(
            file.name().map_err(|e| e.to_string())?.as_ref(),
            "cache/thumbnail.json" | "cache/thumbnail.png"
        );
        if cached {
            continue;
        }
        out.raw_copy_file(file).map_err(|e| e.to_string())?;
    }
    for (name, data) in [
        ("cache/thumbnail.json", metadata.as_slice()),
        ("cache/thumbnail.png", png),
    ] {
        out.start_file(
            name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .map_err(|e| e.to_string())?;
        out.write_all(data).map_err(|e| e.to_string())?;
    }
    Ok(out.finish().map_err(|e| e.to_string())?.into_inner())
}

/// The last line SolidCraft wrote about a failed render, without the temporary folder's path.
/// It can be a passing condition, such as too little free memory, so the report names it.
fn render_failure(mut log: std::fs::File, folder: &std::path::Path) -> String {
    const MAX_LOG: u64 = 64 << 10;
    const MAX_REASON: usize = 400;
    const FAILED: &str = "SolidCraft could not render the picture";
    let mut text = Vec::new();
    if log.seek(SeekFrom::Start(0)).is_ok() {
        let _ = log.take(MAX_LOG).read_to_end(&mut text);
    }
    let text = String::from_utf8_lossy(&text);
    let Some(line) = text.lines().map(str::trim).rfind(|line| !line.is_empty()) else {
        return FAILED.into();
    };
    let line = line.strip_prefix("error: ").unwrap_or(line);
    let reason: String = line
        .replace(folder.to_string_lossy().as_ref(), "the temporary folder")
        .chars()
        .take(MAX_REASON)
        .collect();
    format!("{FAILED}: {reason}")
}

impl SolidCraftWriter {
    /// Adds the Parts library picture SolidCraft renders. The plugin build runs inside
    /// SolidCraft, starts no processes and leaves the design as it is.
    pub(crate) fn with_thumbnail(&self, bytes: Vec<u8>, report: &mut Report) -> Vec<u8> {
        #[cfg(target_family = "wasm")]
        {
            let _ = report;
            bytes
        }
        #[cfg(not(target_family = "wasm"))]
        {
            self.with_rendered_thumbnail(bytes, report)
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn with_rendered_thumbnail(&self, bytes: Vec<u8>, report: &mut Report) -> Vec<u8> {
        // A design too large for SolidCraft's check within the memory budget is too large
        // to render as well.
        if !supported(self.resolved_version())
            || matches!(self.verification, Verification::Off)
            || self.history_check_skipped().is_some()
        {
            return bytes;
        }
        let Ok(cli) = crate::verify::usable_cli(&self.verification) else {
            return bytes;
        };
        let render = || -> Result<Vec<u8>, String> {
            let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
            let design = dir.path().join("design.sc");
            let picture = dir.path().join("picture.png");
            let log = tempfile::tempfile().map_err(|e| e.to_string())?;
            std::fs::write(&design, &bytes).map_err(|e| e.to_string())?;
            let timeout = self.timeout.min(Duration::from_secs(30));
            let mut child =
                crate::verify::spawn(&cli, "render a Parts library picture", |command| {
                    command
                        .arg("render")
                        .arg(&design)
                        .arg("--out")
                        .arg(&picture)
                        .args(["--width", "512", "--height", "384", "--timeout"])
                        .arg(timeout.as_secs().max(1).to_string())
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(log.try_clone().map_or_else(|_| Stdio::null(), Stdio::from));
                })
                .map_err(|e| e.to_string())?;
            let started = Instant::now();
            loop {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => break,
                    Ok(Some(_)) => return Err(render_failure(log, dir.path())),
                    Ok(None) if started.elapsed() < timeout => {
                        std::thread::sleep(Duration::from_millis(20))
                    }
                    unfinished => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(match unfinished {
                            Ok(_) => crate::evaluator::ran_out(started.elapsed()),
                            Err(_) => "SolidCraft picture rendering stopped".to_owned(),
                        });
                    }
                }
            }
            let file = std::fs::File::open(picture).map_err(|e| e.to_string())?;
            let mut png = Vec::new();
            file.take(MAX_PNG as u64 + 1)
                .read_to_end(&mut png)
                .map_err(|e| e.to_string())?;
            add(&bytes, &png)
        };
        match render() {
            Ok(pictured) => pictured,
            Err(why) => {
                report.push(
                    Severity::Info,
                    "Parts library picture",
                    format!(
                        "Picture skipped: {}; open and save in SolidCraft to create it",
                        why.replace(['\n', '\r'], " ")
                    ),
                );
                bytes
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A synthetic single-color PNG. Construct the zlib stream with stored blocks,
    // so the fixture needs no image encoder or external design.
    fn png() -> Vec<u8> {
        fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let mut crc = !0_u32;
            for byte in name.iter().chain(data) {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xedb88320_u32 & (0_u32.wrapping_sub(crc & 1)));
                }
            }
            out.extend_from_slice(name);
            out.extend_from_slice(data);
            out.extend_from_slice(&(!crc).to_be_bytes());
        }
        // 8-bit grayscale: filter byte followed by 512 black pixels per row.
        let pixels = vec![0_u8; 513 * 384];
        let mut zlib = vec![0x78, 0x01];
        let blocks: Vec<_> = pixels.chunks(65535).collect();
        for (i, block) in blocks.iter().enumerate() {
            zlib.push(u8::from(i + 1 == blocks.len()));
            let len = block.len() as u16;
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&(!len).to_le_bytes());
            zlib.extend_from_slice(block);
        }
        let adler = (((pixels.len() as u32) % 65521) << 16) | 1;
        zlib.extend_from_slice(&adler.to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend_from_slice(&512_u32.to_be_bytes());
        header.extend_from_slice(&384_u32.to_be_bytes());
        header.extend_from_slice(&[8, 0, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &header);
        chunk(&mut out, b"IDAT", &zlib);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn cache_hashes_exact_bytes_and_preserves_entries() {
        let bytes = crate::container::Container::new(b"synthetic step payload")
            .unwrap()
            .finish(&serde_json::json!({"features": []}))
            .unwrap();
        let picture = png();
        let pictured = add(&bytes, &picture).unwrap();
        let mut before = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut after = zip::ZipArchive::new(Cursor::new(pictured)).unwrap();
        for i in 0..before.len() {
            let mut original = before.by_index(i).unwrap();
            let name = original.name().unwrap().into_owned();
            let mut kept = after.by_name(&name).unwrap();
            let mut a = Vec::new();
            let mut b = Vec::new();
            original.read_to_end(&mut a).unwrap();
            kept.read_to_end(&mut b).unwrap();
            assert_eq!(a, b);
        }
        let mut document = Vec::new();
        before
            .by_name("document.json")
            .unwrap()
            .read_to_end(&mut document)
            .unwrap();
        let expected = format!("{{\"app\":\"{}\",\"document\":\"{}\",\"format\":\"solidcraft-thumbnail/2\",\"payload\":\"{}\"}}",
            env!("CARGO_PKG_VERSION"), crate::container::hex(&Sha256::digest(&document)), crate::container::hex(&Sha256::digest(&picture)));
        assert_eq!(key(&document, &picture).unwrap(), expected.as_bytes());
        assert_ne!(
            key(b"different document", &picture).unwrap(),
            expected.as_bytes()
        );
        assert_eq!(after.len(), before.len() + 2);
        assert!(key(&document, &vec![0; MAX_PNG + 1]).is_err());
        let mut oversized = picture;
        oversized.resize(MAX_PNG, 0);
        assert!(key(&document, &oversized).is_ok());
        oversized.push(0);
        assert!(key(&document, &oversized).is_err());
    }

    #[test]
    fn a_failed_render_names_solidcrafts_reason() {
        let dir = tempfile::tempdir().unwrap();
        let failure = |written: &str| {
            let mut log = tempfile::tempfile().unwrap();
            log.write_all(written.as_bytes()).unwrap();
            render_failure(log, dir.path())
        };
        let plain = "SolidCraft could not render the picture";
        assert_eq!(failure(""), plain);
        assert_eq!(failure("\n \n"), plain);
        let design = dir.path().join("design.sc");
        let why = failure(&format!(
            "loading\nerror: LimitExceeded: {} needs 10 additional bytes\n\n",
            design.display()
        ));
        assert!(why.starts_with(&format!("{plain}: LimitExceeded: the temporary folder")));
        assert!(why.ends_with("needs 10 additional bytes"), "{why}");
        assert!(failure(&"é".repeat(5000)).chars().count() < 500);
    }

    #[test]
    fn old_targets_and_verification_off_skip_picture() {
        assert!(!supported("0.50.0".parse().unwrap()));
        assert!(!supported("0.18.2".parse().unwrap()));
        assert!(supported("0.51.0".parse().unwrap()));
        let writer = SolidCraftWriter::default().verification(Verification::Off);
        let bytes = vec![1, 2, 3];
        assert_eq!(
            writer.with_thumbnail(bytes.clone(), &mut Report::default()),
            bytes
        );
    }
}

//! Files the user attaches and files an agent sends back.
//!
//! An attachment is stored once in the blob store, copied into the agent's workspace under
//! `uploads/` (so its tools can work on it) and, for images, shown to the model as a
//! model-sized JPEG. An agent sends a workspace file with `fs.share`, which stores a copy in
//! the blob store for Bridge to show and download.

use anyhow::{Context, Result, bail};
use std::path::Path;

/// The largest file a user can attach or an agent can share.
pub const MAX_BYTES: usize = 25 * 1024 * 1024;
/// Longest side and pixel count of the image a model sees (larger ones cost tokens for detail
/// the providers scale away anyway).
const VIEW_EDGE: u32 = 1568;
const VIEW_PIXELS: u64 = 1_200_000;

/// Writes a file only you can read (mode 0600 from the start, never briefly wider), whole or
/// not at all: the bytes go to a temporary file that then replaces the old one.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("tmp{}", uuid::Uuid::new_v4()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    let written = f.write_all(bytes).and_then(|()| f.sync_all());
    drop(f);
    // A failed write must not leave a partly written secret behind under the temporary name.
    written
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

/// The MIME type for a file name, from its extension.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|x| x.1.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "json" => "application/json",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "md" => "text/markdown",
        "txt" | "log" => "text/plain",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// A file name safe to create inside a directory: no path parts, no control characters.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_control() || ":*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_string();
    if clean.is_empty() {
        "file".into()
    } else {
        clean.chars().take(120).collect()
    }
}

/// Copies an attachment into `<workspace>/uploads/`, adding " (2)" and so on when the name is
/// taken by a different file. Returns the path relative to the workspace.
pub fn save_upload(workspace: &Path, name: &str, bytes: &[u8]) -> Result<String> {
    use std::io::{ErrorKind, Write};
    std::fs::create_dir_all(workspace)?;
    let dir = workspace.join("uploads");
    match std::fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            anyhow::ensure!(
                std::fs::symlink_metadata(&dir)?.is_dir(),
                "uploads must be a workspace directory"
            );
        }
        Err(e) => return Err(e).with_context(|| format!("create {}", dir.display())),
    }
    let name = safe_name(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    for n in 1.. {
        let candidate = if n == 1 {
            name.clone()
        } else {
            format!("{stem} ({n}){ext}")
        };
        let path = dir.join(&candidate);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                if let Err(e) = file.write_all(bytes) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(e).with_context(|| format!("write {}", path.display()));
                }
                return Ok(format!("uploads/{candidate}"));
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if std::fs::symlink_metadata(&path)?.is_file()
                    && std::fs::read(&path).is_ok_and(|existing| existing == bytes)
                {
                    return Ok(format!("uploads/{candidate}"));
                }
            }
            Err(e) => return Err(e).with_context(|| format!("create {}", path.display())),
        }
    }
    unreachable!()
}

/// The image a model sees: at most 1568 px on the long side and 1.2 megapixels, transparent
/// parts on white, as JPEG. Fails for formats it can't decode (HEIC, SVG).
pub fn view_image(bytes: &[u8]) -> Result<Vec<u8>> {
    let img = image::load_from_memory(bytes).context("not an image this runtime can read")?;
    let (w, h) = (img.width().max(1), img.height().max(1));
    let edge = (VIEW_EDGE as f64 / w.max(h) as f64).min(1.0);
    let area = (VIEW_PIXELS as f64 / (w as f64 * h as f64)).sqrt().min(1.0);
    let scale = edge.min(area);
    let img = if scale < 1.0 {
        img.resize(
            ((w as f64 * scale) as u32).max(1),
            ((h as f64 * scale) as u32).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let mut rgb = image::RgbImage::new(rgba.width(), rgba.height());
    for (src, dst) in rgba.pixels().zip(rgb.pixels_mut()) {
        let a = src[3] as u32;
        for c in 0..3 {
            dst[c] = ((src[c] as u32 * a + 255 * (255 - a)) / 255) as u8;
        }
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&rgb)
        .context("encode JPEG")?;
    Ok(out)
}

/// The text of a PDF, using poppler's `pdftotext`.
pub fn pdf_text(path: &Path) -> Result<String> {
    let out = std::process::Command::new("pdftotext")
        .args(["-layout", "-enc", "UTF-8"])
        .arg(path)
        .arg("-")
        .output()
        .context(
            "reading PDFs needs pdftotext (poppler-utils); install it or use fs.view(path, {page})",
        )?;
    if !out.status.success() {
        bail!("pdftotext: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// One page of a PDF as a JPEG, using poppler's `pdftoppm`.
pub fn pdf_page(path: &Path, page: u32) -> Result<Vec<u8>> {
    let out = std::process::Command::new("pdftoppm")
        .args(["-jpeg", "-r", "110", "-singlefile"])
        .args(["-f", &page.to_string(), "-l", &page.to_string()])
        .arg(path)
        .output()
        .context("looking at PDF pages needs pdftoppm (poppler-utils)")?;
    if !out.status.success() || out.stdout.is_empty() {
        bail!("pdftoppm: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// "1.2 MB" and so on.
pub fn size_text(n: u64) -> String {
    match n {
        n if n < 1024 => format!("{n} B"),
        n if n < 1024 * 1024 => format!("{} KB", n.div_ceil(1024)),
        n => format!("{:.1} MB", n as f64 / 1024.0 / 1024.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_files_are_only_yours_and_replaced_whole() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("vault.toml");
        write_private(&p, b"first").unwrap();
        write_private(&p, b"second").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"second");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "no temp file left"
        );
    }

    #[test]
    fn names_and_uploads() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\x\\a:b.txt"), "a_b.txt");
        assert_eq!(safe_name(".."), "file");
        let dir = std::env::temp_dir().join(format!("bn-files-{}", uuid::Uuid::new_v4()));
        assert_eq!(save_upload(&dir, "a.txt", b"one").unwrap(), "uploads/a.txt");
        assert_eq!(save_upload(&dir, "a.txt", b"one").unwrap(), "uploads/a.txt");
        assert_eq!(
            save_upload(&dir, "a.txt", b"two").unwrap(),
            "uploads/a (2).txt"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn uploads_refuse_a_symlinked_directory() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("workspace");
        let outside = dir.path().join("outside");
        std::fs::create_dir(&ws).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, ws.join("uploads")).unwrap();
        assert!(save_upload(&ws, "note.txt", b"note").is_err());
        assert_eq!(std::fs::read_dir(outside).unwrap().count(), 0);
    }

    #[test]
    fn big_images_shrink_to_jpeg() {
        let img = image::RgbaImage::from_pixel(4000, 1000, image::Rgba([10, 20, 30, 0]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let view = image::load_from_memory(&view_image(&png).unwrap()).unwrap();
        assert!(view.width() <= 1568 && view.width() > 1500);
        assert!(view.width() as u64 * view.height() as u64 <= 1_200_000);
        // Fully transparent pixels become white.
        assert!(view.to_rgb8().get_pixel(5, 5)[0] > 240);
        assert!(view_image(b"not an image").is_err());
    }
}

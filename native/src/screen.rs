//! Screen images for desktop use: frames, scaling, changed regions, JPEG, marks and OCR.
//!
//! Everything works on plain RGB buffers, so the Linux (X11) and macOS backends share it.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn area(&self) -> i64 {
        self.w.max(0) as i64 * self.h.max(0) as i64
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect {
            x,
            y,
            w: (self.x + self.w).max(o.x + o.w) - x,
            h: (self.y + self.h).max(o.y + o.h) - y,
        }
    }
    /// Whether the two touch or are closer than `gap` pixels.
    pub fn near(&self, o: &Rect, gap: i32) -> bool {
        self.x - gap < o.x + o.w
            && o.x - gap < self.x + self.w
            && self.y - gap < o.y + o.h
            && o.y - gap < self.y + self.h
    }
    /// Clamped to a `w`×`h` screen; `None` if nothing is left.
    pub fn clamp(&self, w: u32, h: u32) -> Option<Rect> {
        let x0 = self.x.max(0);
        let y0 = self.y.max(0);
        let x1 = (self.x + self.w).min(w as i32);
        let y1 = (self.y + self.h).min(h as i32);
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
    pub fn scaled(&self, s: f64) -> Rect {
        Rect {
            x: (self.x as f64 * s).round() as i32,
            y: (self.y as f64 * s).round() as i32,
            w: (self.w as f64 * s).round() as i32,
            h: (self.h as f64 * s).round() as i32,
        }
    }
}

impl std::fmt::Display for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}×{} at {},{}", self.w, self.h, self.x, self.y)
    }
}

/// An RGB image of the screen (or part of it).
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgb: Vec<u8>,
}

impl Frame {
    /// From 32-bit little-endian pixels (X11 ZPixmap at depth 24/32: B, G, R, pad).
    pub fn from_bgrx(data: &[u8], w: u32, h: u32) -> Frame {
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for px in data.as_chunks::<4>().0.iter().take((w * h) as usize) {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        Frame { w, h, rgb }
    }

    /// From a BMP file (what macOS `screencapture -t bmp` writes): 24 or 32 bits, either row order.
    pub fn from_bmp(b: &[u8]) -> Result<Frame> {
        if b.len() < 54 || &b[..2] != b"BM" {
            bail!("not a BMP image");
        }
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let offset = u32_at(10) as usize;
        let w = u32_at(18) as i32;
        let h = u32_at(22) as i32;
        let bpp = u16::from_le_bytes([b[28], b[29]]) as usize;
        if w <= 0 || h == 0 || !(bpp == 24 || bpp == 32) {
            bail!("unsupported BMP ({bpp} bits)");
        }
        let (w, top_down, h) = (w as u32, h < 0, h.unsigned_abs());
        let stride = (w as usize * bpp / 8).div_ceil(4) * 4;
        if b.len() < offset + stride * h as usize {
            bail!("truncated BMP");
        }
        // 32-bit images may declare their channel layout with bit masks (BI_BITFIELDS).
        let compression = u32_at(30);
        let masks = if bpp == 32 && compression == 3 && b.len() >= 66 {
            Some([u32_at(54), u32_at(58), u32_at(62)])
        } else {
            None
        };
        let channel = |v: u32, mask: u32| -> u8 {
            if mask == 0 {
                return 0;
            }
            let shifted = (v & mask) >> mask.trailing_zeros();
            let bits = (mask >> mask.trailing_zeros()).count_ones();
            if bits >= 8 {
                (shifted >> (bits - 8)) as u8
            } else {
                ((shifted * 255) / ((1 << bits) - 1)) as u8
            }
        };
        let mut rgb = vec![0u8; (w * h * 3) as usize];
        for y in 0..h as usize {
            let src_row = if top_down { y } else { h as usize - 1 - y };
            let row = &b[offset + src_row * stride..];
            for x in 0..w as usize {
                let p = &row[x * bpp / 8..];
                let o = (y * w as usize + x) * 3;
                if let Some([r, g, bl]) = masks {
                    let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                    rgb[o] = channel(v, r);
                    rgb[o + 1] = channel(v, g);
                    rgb[o + 2] = channel(v, bl);
                } else {
                    rgb[o] = p[2];
                    rgb[o + 1] = p[1];
                    rgb[o + 2] = p[0];
                }
            }
        }
        Ok(Frame { w, h, rgb })
    }

    fn px(&self, x: u32, y: u32) -> &[u8] {
        let o = ((y * self.w + x) * 3) as usize;
        &self.rgb[o..o + 3]
    }

    /// Box-filtered resize (good for shrinking screenshots).
    pub fn resized(&self, w: u32, h: u32) -> Frame {
        if w == self.w && h == self.h {
            return self.clone();
        }
        let mut out = vec![0u8; (w * h * 3) as usize];
        let sx = self.w as f64 / w as f64;
        let sy = self.h as f64 / h as f64;
        for y in 0..h {
            let y0 = (y as f64 * sy) as u32;
            let y1 = (((y + 1) as f64 * sy).ceil() as u32).clamp(y0 + 1, self.h);
            for x in 0..w {
                let x0 = (x as f64 * sx) as u32;
                let x1 = (((x + 1) as f64 * sx).ceil() as u32).clamp(x0 + 1, self.w);
                let mut acc = [0u32; 3];
                let mut n = 0;
                for yy in y0..y1 {
                    for xx in x0..x1 {
                        let p = self.px(xx, yy);
                        acc[0] += p[0] as u32;
                        acc[1] += p[1] as u32;
                        acc[2] += p[2] as u32;
                        n += 1;
                    }
                }
                let o = ((y * w + x) * 3) as usize;
                for c in 0..3 {
                    out[o + c] = (acc[c] / n.max(1)) as u8;
                }
            }
        }
        Frame { w, h, rgb: out }
    }

    /// Shrinks to fit `max_w`×`max_h`, keeping the aspect ratio. Returns the frame and the scale
    /// from screen pixels to image pixels (1.0 when it already fits).
    pub fn fit(&self, max_w: u32, max_h: u32) -> (Frame, f64) {
        let s = (max_w as f64 / self.w as f64)
            .min(max_h as f64 / self.h as f64)
            .min(1.0);
        if s >= 1.0 {
            return (self.clone(), 1.0);
        }
        let w = ((self.w as f64 * s).round() as u32).max(1);
        let h = ((self.h as f64 * s).round() as u32).max(1);
        (self.resized(w, h), s)
    }

    pub fn crop(&self, r: Rect) -> Frame {
        let Some(r) = r.clamp(self.w, self.h) else {
            return Frame::default();
        };
        let mut rgb = Vec::with_capacity((r.w * r.h * 3) as usize);
        for y in r.y..r.y + r.h {
            let o = ((y as u32 * self.w + r.x as u32) * 3) as usize;
            rgb.extend_from_slice(&self.rgb[o..o + (r.w * 3) as usize]);
        }
        Frame {
            w: r.w as u32,
            h: r.h as u32,
            rgb,
        }
    }

    pub fn jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, quality)
            .encode(
                &self.rgb,
                self.w as u16,
                self.h as u16,
                jpeg_encoder::ColorType::Rgb,
            )
            .context("encode JPEG")?;
        Ok(out)
    }

    /// Portable pixmap, which tesseract reads directly.
    pub fn ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        out.extend_from_slice(&self.rgb);
        out
    }

    /// Grayscale, optionally inverted (light text on dark buttons reads better inverted).
    pub fn gray(&self, invert: bool) -> Frame {
        let mut out = Vec::with_capacity(self.rgb.len());
        for p in self.rgb.as_chunks::<3>().0 {
            let v = ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8;
            let v = if invert { 255 - v } else { v };
            out.extend_from_slice(&[v, v, v]);
        }
        Frame {
            w: self.w,
            h: self.h,
            rgb: out,
        }
    }

    /// Text as dark marks on white, whatever the colors: each pixel's distance from its
    /// block's most common shade. Buttons and dark panels vanish, so light-on-dark text reads
    /// like any other.
    pub fn flattened(&self, block: u32) -> Frame {
        let lum: Vec<u8> = self
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
            .collect();
        let mut out = vec![255u8; lum.len() * 3];
        for by in (0..self.h).step_by(block as usize) {
            for bx in (0..self.w).step_by(block as usize) {
                let (x1, y1) = ((bx + block).min(self.w), (by + block).min(self.h));
                let mut hist = [0u32; 32];
                for y in by..y1 {
                    for x in bx..x1 {
                        hist[(lum[(y * self.w + x) as usize] >> 3) as usize] += 1;
                    }
                }
                // Backgrounds are the shades that cover much of the block: one, or two where a
                // box edge crosses it. Text strokes never cover that much.
                let total: u32 = hist.iter().sum();
                let first = (0..32).max_by_key(|&i| hist[i]).unwrap_or(31);
                let second = (0..32)
                    .filter(|&i| (i as i32 - first as i32).abs() > 1)
                    .max_by_key(|&i| hist[i])
                    .filter(|&i| hist[i] * 5 >= total);
                let modes: Vec<i32> = std::iter::once(first)
                    .chain(second)
                    .map(|b| b as i32 * 8 + 4)
                    .collect();
                for y in by..y1 {
                    for x in bx..x1 {
                        let i = (y * self.w + x) as usize;
                        let near = modes
                            .iter()
                            .map(|m| (lum[i] as i32 - m).abs())
                            .min()
                            .unwrap_or(0);
                        let d = (near * 3).min(255) as u8;
                        out[i * 3..i * 3 + 3].copy_from_slice(&[255 - d, 255 - d, 255 - d]);
                    }
                }
            }
        }
        Frame {
            w: self.w,
            h: self.h,
            rgb: out,
        }
    }

    /// A hash of the whole image: equal fingerprints mean nothing visible changed.
    pub fn fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.w, self.h).hash(&mut h);
        self.rgb.hash(&mut h);
        h.finish()
    }

    /// Regions that differ from `prev`, as merged rectangles (at most `max`).
    pub fn changed(&self, prev: &Frame, max: usize) -> Vec<Rect> {
        if prev.w != self.w || prev.h != self.h {
            return vec![Rect::new(0, 0, self.w as i32, self.h as i32)];
        }
        const T: u32 = 16;
        let (tw, th) = (self.w.div_ceil(T), self.h.div_ceil(T));
        let mut dirty = vec![false; (tw * th) as usize];
        for ty in 0..th {
            for tx in 0..tw {
                let x0 = tx * T;
                let x1 = (x0 + T).min(self.w);
                'tile: for y in ty * T..((ty + 1) * T).min(self.h) {
                    let o = ((y * self.w + x0) * 3) as usize;
                    let len = ((x1 - x0) * 3) as usize;
                    if self.rgb[o..o + len] != prev.rgb[o..o + len] {
                        dirty[(ty * tw + tx) as usize] = true;
                        break 'tile;
                    }
                }
            }
        }
        // Connected groups of changed tiles, then merge groups that nearly touch.
        let mut seen = vec![false; dirty.len()];
        let mut rects = Vec::new();
        for start in 0..dirty.len() {
            if !dirty[start] || seen[start] {
                continue;
            }
            let mut stack = vec![start];
            seen[start] = true;
            let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
            while let Some(i) = stack.pop() {
                let (tx, ty) = (i as u32 % tw, i as u32 / tw);
                x0 = x0.min(tx);
                y0 = y0.min(ty);
                x1 = x1.max(tx);
                y1 = y1.max(ty);
                let mut push = |nx: i64, ny: i64| {
                    if nx >= 0 && ny >= 0 && (nx as u32) < tw && (ny as u32) < th {
                        let j = (ny as u32 * tw + nx as u32) as usize;
                        if dirty[j] && !seen[j] {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                };
                let (x, y) = (tx as i64, ty as i64);
                push(x - 1, y);
                push(x + 1, y);
                push(x, y - 1);
                push(x, y + 1);
            }
            let r = Rect::new(
                (x0 * T) as i32,
                (y0 * T) as i32,
                (((x1 + 1) * T).min(self.w) - x0 * T) as i32,
                (((y1 + 1) * T).min(self.h) - y0 * T) as i32,
            );
            rects.push(r);
        }
        merge(rects, T as i32, max)
    }

    /// Draws a rectangle outline.
    pub fn outline(&mut self, r: Rect, color: [u8; 3], t: i32) {
        let Some(r) = r.clamp(self.w, self.h) else {
            return;
        };
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let edge = x < r.x + t || x >= r.x + r.w - t || y < r.y + t || y >= r.y + r.h - t;
                if edge {
                    let o = ((y as u32 * self.w + x as u32) * 3) as usize;
                    self.rgb[o..o + 3].copy_from_slice(&color);
                }
            }
        }
    }

    /// Draws a small number label (for set-of-marks screenshots) with its top-left at x, y.
    pub fn label(&mut self, x: i32, y: i32, text: &str, fg: [u8; 3], bg: [u8; 3]) {
        const S: i32 = 2; // each font pixel is 2×2
        let digits: Vec<usize> = text
            .chars()
            .filter_map(|c| c.to_digit(10).map(|d| d as usize))
            .collect();
        let w = digits.len() as i32 * 4 * S + S;
        let h = 5 * S + 2 * S;
        let bx = Rect::new(x, y, w, h);
        if let Some(b) = bx.clamp(self.w, self.h) {
            for yy in b.y..b.y + b.h {
                for xx in b.x..b.x + b.w {
                    let o = ((yy as u32 * self.w + xx as u32) * 3) as usize;
                    self.rgb[o..o + 3].copy_from_slice(&bg);
                }
            }
        }
        for (i, d) in digits.iter().enumerate() {
            for (row, bits) in DIGITS[*d].iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) == 0 {
                        continue;
                    }
                    for dy in 0..S {
                        for dx in 0..S {
                            let px = x + S + i as i32 * 4 * S + col * S + dx;
                            let py = y + S + row as i32 * S + dy;
                            if px >= 0 && py >= 0 && (px as u32) < self.w && (py as u32) < self.h {
                                let o = ((py as u32 * self.w + px as u32) * 3) as usize;
                                self.rgb[o..o + 3].copy_from_slice(&fg);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// 3×5 digits, one row per entry, high bit on the left.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// Merges rectangles that overlap or nearly touch, then the closest pairs until at most `max`.
pub fn merge(mut rects: Vec<Rect>, gap: i32, max: usize) -> Vec<Rect> {
    loop {
        let mut merged = false;
        'outer: for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                if rects[i].near(&rects[j], gap) {
                    let u = rects[i].union(&rects[j]);
                    rects[i] = u;
                    rects.remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
        if !merged {
            break;
        }
    }
    while rects.len() > max.max(1) {
        // Merge the pair whose union grows the least.
        let mut best = (0, 1, i64::MAX);
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let u = rects[i].union(&rects[j]);
                let cost = u.area() - rects[i].area() - rects[j].area();
                if cost < best.2 {
                    best = (i, j, cost);
                }
            }
        }
        let u = rects[best.0].union(&rects[best.1]);
        rects[best.0] = u;
        rects.remove(best.1);
    }
    rects.sort_by_key(|r| (r.y, r.x));
    rects
}

/// A line of text found by OCR, in screen pixels.
#[derive(Clone, Debug, Serialize)]
pub struct OcrLine {
    pub text: String,
    pub rect: Rect,
    /// Word boxes, so a phrase inside a line can be clicked precisely.
    #[serde(skip)]
    pub words: Vec<(String, Rect)>,
}

pub fn tesseract() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BRIDGE_TESSERACT") {
        let p = PathBuf::from(p);
        return p.exists().then_some(p);
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .chain(["/opt/homebrew/bin".into(), "/usr/local/bin".into()])
            .map(|d| d.join("tesseract"))
            .find(|p| p.is_file())
    })
}

/// Reads text from a frame (or one region of it) with tesseract. Small UI text is enlarged
/// first, which makes recognition far more reliable.
pub fn ocr(frame: &Frame, region: Option<Rect>, scratch: &std::path::Path) -> Result<Vec<OcrLine>> {
    let bin = tesseract()
        .context("OCR needs tesseract (install the tesseract or tesseract-ocr package)")?;
    let region = region
        .and_then(|r| r.clamp(frame.w, frame.h))
        .unwrap_or(Rect::new(0, 0, frame.w as i32, frame.h as i32));
    let crop = frame.crop(region);
    if crop.w < 4 || crop.h < 4 {
        return Ok(vec![]);
    }
    let up = if crop.w * crop.h < 1_200_000 { 2 } else { 1 };
    let img = if up > 1 {
        crop.resized(crop.w * up, crop.h * up)
    } else {
        crop
    };
    std::fs::create_dir_all(scratch)?;
    // Two passes in parallel: as drawn, and flattened (for light text on dark backgrounds).
    let run = |img: Frame| -> Result<String> {
        let file = scratch.join(format!("ocr-{}.ppm", uuid::Uuid::new_v4().simple()));
        std::fs::write(&file, img.ppm())?;
        let out = std::process::Command::new(&bin)
            .arg(&file)
            .args(["stdout", "--psm", "11", "tsv"])
            .env("OMP_THREAD_LIMIT", "1")
            .stderr(std::process::Stdio::null())
            .output();
        let _ = std::fs::remove_file(&file);
        let out = out.with_context(|| format!("run {}", bin.display()))?;
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    };
    let (plain, inverted) = std::thread::scope(|s| {
        let a = s.spawn(|| run(img.gray(false)));
        let b = s.spawn(|| run(img.flattened(32 * up)));
        (a.join(), b.join())
    });
    let mut lines = parse_tsv(
        &plain.map_err(|_| anyhow::anyhow!("OCR crashed"))??,
        up as f64,
        region,
    );
    let extra = parse_tsv(
        &inverted.map_err(|_| anyhow::anyhow!("OCR crashed"))??,
        up as f64,
        region,
    );
    for l in extra {
        if !lines.iter().any(|x| x.rect.near(&l.rect, 0)) {
            lines.push(l);
        }
    }
    lines.sort_by_key(|l| (l.rect.y / 8, l.rect.x));
    Ok(lines)
}

/// Groups tesseract's word rows into lines, mapping boxes back to screen pixels.
pub fn parse_tsv(tsv: &str, up: f64, region: Rect) -> Vec<OcrLine> {
    let mut lines: Vec<((u32, u32, u32), OcrLine)> = Vec::new();
    for row in tsv.lines().skip(1) {
        let c: Vec<&str> = row.split('\t').collect();
        if c.len() < 12 || c[0] != "5" {
            continue;
        }
        let text = c[11].trim();
        let conf: f64 = c[10].parse().unwrap_or(-1.0);
        if text.is_empty() || conf < 40.0 {
            continue;
        }
        let n = |i: usize| c[i].parse::<f64>().unwrap_or(0.0);
        let r = Rect::new(
            region.x + (n(6) / up).round() as i32,
            region.y + (n(7) / up).round() as i32,
            (n(8) / up).round() as i32,
            (n(9) / up).round() as i32,
        );
        let key = (
            c[2].parse().unwrap_or(0),
            c[3].parse().unwrap_or(0),
            c[4].parse().unwrap_or(0),
        );
        match lines.iter_mut().find(|(k, _)| *k == key) {
            Some((_, l)) => {
                l.text.push(' ');
                l.text.push_str(text);
                l.rect = l.rect.union(&r);
                l.words.push((text.to_string(), r));
            }
            None => lines.push((
                key,
                OcrLine {
                    text: text.to_string(),
                    rect: r,
                    words: vec![(text.to_string(), r)],
                },
            )),
        }
    }
    let mut out: Vec<OcrLine> = lines.into_iter().map(|(_, l)| l).collect();
    out.sort_by_key(|l| (l.rect.y / 8, l.rect.x));
    out
}

/// Finds `needle` in OCR lines (case-insensitive) and returns the box of the matching words.
pub fn find_text(lines: &[OcrLine], needle: &str) -> Option<Rect> {
    let n = needle.trim().to_lowercase();
    if n.is_empty() {
        return None;
    }
    let want: Vec<&str> = n.split_whitespace().collect();
    // Exact word sequence first, then any line containing it.
    for l in lines {
        let words: Vec<String> = l.words.iter().map(|(w, _)| w.to_lowercase()).collect();
        for i in 0..words.len() {
            if i + want.len() <= words.len()
                && want.iter().enumerate().all(|(k, w)| {
                    words[i + k].trim_matches(|c: char| !c.is_alphanumeric())
                        == w.trim_matches(|c: char| !c.is_alphanumeric())
                })
            {
                let mut r = l.words[i].1;
                for k in 1..want.len() {
                    r = r.union(&l.words[i + k].1);
                }
                return Some(r);
            }
        }
    }
    lines
        .iter()
        .find(|l| l.text.to_lowercase().contains(&n))
        .map(|l| l.rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: u8) -> Frame {
        Frame {
            w,
            h,
            rgb: vec![c; (w * h * 3) as usize],
        }
    }

    #[test]
    fn changed_regions_are_merged_boxes() {
        let a = solid(320, 200, 10);
        let mut b = a.clone();
        b.outline(Rect::new(40, 40, 30, 20), [255, 0, 0], 2);
        b.outline(Rect::new(250, 150, 20, 20), [0, 255, 0], 1);
        let r = b.changed(&a, 8);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(r[0].contains(40, 40) && r[0].contains(69, 59));
        assert!(r[1].contains(255, 155));
        assert!(a.changed(&a, 8).is_empty());
        assert_ne!(a.fingerprint(), b.fingerprint());
        // Many small changes collapse to the cap.
        let mut c = a.clone();
        for i in 0..10 {
            c.outline(Rect::new(i * 32, (i % 3) * 64, 4, 4), [1, 2, 3], 1);
        }
        assert!(c.changed(&a, 3).len() <= 3);
    }

    #[test]
    fn resize_fit_crop_and_formats() {
        let mut f = solid(200, 100, 0);
        f.outline(Rect::new(0, 0, 100, 100), [200, 200, 200], 100);
        let (small, s) = f.fit(100, 100);
        assert_eq!((small.w, small.h), (100, 50));
        assert!((s - 0.5).abs() < 1e-9);
        assert_eq!(small.px(10, 10)[0], 200);
        assert_eq!(small.px(90, 10)[0], 0);
        let c = f.crop(Rect::new(90, 0, 50, 10));
        assert_eq!((c.w, c.h), (50, 10));
        assert!(f.jpeg(70).unwrap().starts_with(&[0xFF, 0xD8]));
        assert!(f.ppm().starts_with(b"P6\n200 100\n255\n"));
        let mut m = solid(60, 30, 255);
        m.label(2, 2, "12", [0, 0, 0], [255, 230, 0]);
        assert_ne!(m.fingerprint(), solid(60, 30, 255).fingerprint());
    }

    #[test]
    fn bmp_bottom_up_32_bit() {
        // 2×2: bottom row first in the file.
        let mut b = vec![0u8; 54];
        b[0] = b'B';
        b[1] = b'M';
        b[10] = 54;
        b[18] = 2;
        b[22] = 2;
        b[28] = 32;
        // bottom row: blue, white; top row: red, green (BGRA)
        b.extend_from_slice(&[255, 0, 0, 0, 255, 255, 255, 0]);
        b.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0]);
        let f = Frame::from_bmp(&b).unwrap();
        assert_eq!(f.px(0, 0), &[255, 0, 0]);
        assert_eq!(f.px(1, 0), &[0, 255, 0]);
        assert_eq!(f.px(0, 1), &[0, 0, 255]);
    }

    #[test]
    fn bmp_with_channel_masks() {
        // 1×1, top-down, BI_BITFIELDS with RGBA byte order (R in the lowest byte).
        let mut b = vec![0u8; 66];
        b[0] = b'B';
        b[1] = b'M';
        b[10] = 66;
        b[14] = 40;
        b[18] = 1;
        b[22..26].copy_from_slice(&(-1i32).to_le_bytes());
        b[28] = 32;
        b[30] = 3;
        b[54..58].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        b[58..62].copy_from_slice(&0x0000_FF00u32.to_le_bytes());
        b[62..66].copy_from_slice(&0x00FF_0000u32.to_le_bytes());
        b.extend_from_slice(&[10, 20, 30, 255]);
        let f = Frame::from_bmp(&b).unwrap();
        assert_eq!(f.px(0, 0), &[10, 20, 30]);
    }

    #[test]
    fn tesseract_tsv_becomes_lines_in_screen_pixels() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
5\t1\t1\t1\t1\t1\t20\t40\t60\t20\t95\tSave\n\
5\t1\t1\t1\t1\t2\t90\t40\t40\t20\t93\tAs\n\
5\t1\t2\t1\t1\t1\t200\t300\t80\t20\t12\tnoise\n\
5\t1\t3\t1\t1\t1\t20\t100\t100\t20\t90\tCancel\n";
        let lines = parse_tsv(tsv, 2.0, Rect::new(100, 50, 400, 300));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Save As");
        assert_eq!(lines[0].rect, Rect::new(110, 70, 55, 10));
        let r = find_text(&lines, "as").unwrap();
        assert_eq!(r, Rect::new(145, 70, 20, 10));
        assert!(find_text(&lines, "cancel").is_some());
        assert!(find_text(&lines, "missing").is_none());
    }
}

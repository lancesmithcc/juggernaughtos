//! The brand gate: every asset is checked here before the owner sees it as
//! ready. Errors → `rejected` (with the report, so the agent can fix it);
//! serious warnings (`needs_review`) → `review`, never auto-filed as final;
//! plain notes only → `review`. Owner approval moves it to `final`.
//!
//! Besides palette and font checks, rasters get a content check: a flat
//! colour or a smooth gradient with nothing in it is a placeholder, not a
//! photo; an "icon" that is one plain blob doesn't depict anything. What counts
//! as enough detail depends on what the image is meant to be ([`ImageRole`]).

use crate::lint::{Finding, Severity};
use crate::BrandStandards;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateReport {
    pub passed: bool,
    /// A serious finding the owner must look at (placeholder-looking image, old
    /// logo, substituted fonts...). Such an asset is never filed as final
    /// automatically, even when nothing is an outright error.
    #[serde(default)]
    pub needs_review: bool,
    pub summary: String,
    pub findings: Vec<Finding>,
}

impl GateReport {
    pub fn from(findings: Vec<Finding>, what: &str) -> Self {
        let errors = findings.iter().filter(|f| f.severity == Severity::Error).count();
        let serious = findings.iter().filter(|f| f.review && f.severity != Severity::Error).count();
        let warns = findings.iter().filter(|f| f.severity == Severity::Warn).count();
        let summary = match (errors, serious, warns) {
            (0, 0, 0) => format!("{what} matches the brand."),
            (0, 0, w) => format!("{what} is on brand with {w} note(s)."),
            (0, s, _) => format!("{what} needs a closer look before it's used: {s} issue(s) found."),
            (e, _, _) => format!("{what} breaks {e} brand rule(s)."),
        };
        Self { passed: errors == 0, needs_review: errors == 0 && serious > 0, summary, findings }
    }

    /// Add findings found outside this crate (fonts substituted by the
    /// renderer, an out-of-date logo) and recompute the verdict.
    pub fn with(mut self, extra: impl IntoIterator<Item = Finding>, what: &str) -> Self {
        self.findings.extend(extra);
        Self::from(self.findings, what)
    }

    /// The library status for a new asset: `rejected` on errors, else `review`.
    /// `wanted` is what the caller would file it as (e.g. `final` for something
    /// the owner already chose); serious findings downgrade that to `review`.
    pub fn status<'a>(&self, wanted: &'a str) -> &'a str {
        if !self.passed && wanted != "final" {
            "rejected"
        } else if !self.passed || self.needs_review {
            "review"
        } else {
            wanted
        }
    }
}

/// How strict colour checks are for this kind of asset.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Strictness {
    /// Logos, icons, cards, signatures: every colour must be a brand colour.
    Exact,
    /// Photos and textures: a natural photo can't be on-palette; only note it.
    #[default]
    Loose,
}

/// What an image is meant to be; decides how much detail it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRole {
    /// A general "image": judged by what it looks like (photo or graphic).
    #[default]
    Unknown,
    Photo,
    Illustration,
    Icon,
    Texture,
    Logo,
    /// A composed layout (card, social post, signature, poster): no content check.
    Layout,
}

/// Everything the gate needs to know besides the file itself.
#[derive(Debug, Clone, Default)]
pub struct GateContext {
    pub strictness: Strictness,
    pub role: ImageRole,
    /// Brand font families the renderer had to substitute (from jugg-print's
    /// `missing_brand_fonts`) when this asset was made. Empty for assets that
    /// carry no brand type.
    pub missing_fonts: Vec<String>,
}

pub fn check_file(brand: &BrandStandards, path: &std::path::Path, strict: Strictness) -> GateReport {
    check_file_with(brand, path, &GateContext { strictness: strict, ..Default::default() })
}

pub fn check_file_with(brand: &BrandStandards, path: &std::path::Path, ctx: &GateContext) -> GateReport {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let Ok(bytes) = std::fs::read(path) else {
        return GateReport::from(vec![Finding::error("asset.unreadable", "file could not be read")], "This file");
    };
    let strict = ctx.strictness;
    let (report, what) = match ext.as_str() {
        "svg" => (check_svg(brand, &String::from_utf8_lossy(&bytes), strict), "This artwork"),
        "png" | "jpg" | "jpeg" | "webp" => (check_raster_as(brand, &bytes, strict, ctx.role), "This image"),
        "pdf" => (check_pdf(&bytes), "This PDF"),
        "html" | "htm" => (check_html(brand, &String::from_utf8_lossy(&bytes)), "This email design"),
        "css" => (GateReport::from(crate::lint_css(brand, &String::from_utf8_lossy(&bytes)), "This stylesheet"), "This stylesheet"),
        _ => return GateReport { passed: true, needs_review: false, summary: "No brand checks apply to this file type.".into(), findings: vec![] },
    };
    report.with(font_fallback(&ctx.missing_fonts), what)
}

/// Renders that used a stand-in for the brand fonts don't match the brand.
pub fn font_fallback(missing: &[String]) -> Option<Finding> {
    let missing: Vec<&str> = missing.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    (!missing.is_empty()).then(|| {
        Finding::review(
            "print.font.fallback",
            format!(
                "made with a stand-in font: {} {} installed, so the type doesn't match the brand; install the font{} and make it again",
                missing.join(" and "),
                if missing.len() > 1 { "aren't" } else { "isn't" },
                if missing.len() > 1 { "s" } else { "" }
            ),
        )
    })
}

/// Asset kinds that show the logo inside a layout (as library kind strings).
/// Logo files themselves aren't listed: an old logo file is simply the old logo.
pub const LOGO_BEARING_KINDS: [&str; 5] = ["business_card", "email_signature", "social_post", "poster", "pdf"];

/// An asset made before the brand's current logo was adopted still shows the
/// old one. `asset_brand_version` is the brand version the asset was made under.
pub fn outdated_logo(brand: &BrandStandards, kind: &str, asset_brand_version: Option<u32>) -> Option<Finding> {
    let since = brand.logo.changed_at_version?;
    let made = asset_brand_version?;
    (LOGO_BEARING_KINDS.contains(&kind) && made < since).then(|| {
        Finding::review("brand.logo.outdated", "made before the current logo was adopted, so it may show the old logo; make it again")
    })
}

// ------------------------------------------------------------------ colour science

fn hex_rgb(h: &str) -> Option<[f64; 3]> {
    let h = h.trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
    if h.len() != 6 {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f64 / 255.0);
    Some([p(0)?, p(2)?, p(4)?])
}

fn lab(rgb: [f64; 3]) -> [f64; 3] {
    let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (lin(rgb[0]), lin(rgb[1]), lin(rgb[2]));
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIE76 ΔE: ~2 is barely visible, ~10 clearly different.
fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn palette(brand: &BrandStandards) -> Vec<(String, [f64; 3])> {
    brand.colors.iter().filter_map(|c| hex_rgb(&c.hex).map(|rgb| (c.slug.clone(), lab(rgb)))).collect()
}

fn nearest(p: &[(String, [f64; 3])], c: [f64; 3]) -> (String, f64) {
    p.iter().map(|(s, l)| (s.clone(), delta_e(*l, c))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default()
}

// ------------------------------------------------------------------ per type

pub fn check_svg(brand: &BrandStandards, svg: &str, strict: Strictness) -> GateReport {
    let mut f = Vec::new();
    if svg.contains("<script") || svg.contains("javascript:") || regex::Regex::new(r#"\son[a-z]+\s*="#).unwrap().is_match(svg) {
        f.push(Finding::error("asset.svg.active_content", "SVG contains scripts or event handlers"));
    }
    let pal = palette(brand);
    let hex = regex::Regex::new(r"#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{3})\b").unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for m in hex.find_iter(svg) {
        let v = m.as_str().to_ascii_lowercase();
        if !seen.insert(v.clone()) {
            continue;
        }
        let Some(rgb) = hex_rgb(&v) else { continue };
        let (slug, d) = nearest(&pal, lab(rgb));
        if d > 10.0 {
            let msg = format!("{v} is not a brand colour (closest: {slug}, ΔE {d:.0})");
            f.push(if strict == Strictness::Exact { Finding::error("brand.color.off_palette", msg) } else { Finding::warn("brand.color.off_palette", msg) });
        } else if d > 2.5 {
            f.push(Finding::warn("brand.color.near_palette", format!("{v} is close to {slug} (ΔE {d:.1}); snap it to the exact token")));
        }
    }
    let ff = regex::Regex::new(r#"font-family\s*[=:]\s*["']?([^;"'>,]+)"#).unwrap();
    let fonts: Vec<String> = brand.font_families().iter().map(|s| s.to_ascii_lowercase()).collect();
    for c in ff.captures_iter(svg) {
        let fam = c[1].trim().trim_matches('\'').to_ascii_lowercase();
        if !fam.is_empty() && !fonts.contains(&fam) {
            f.push(Finding::error("brand.font.off_brand", format!("font “{}” is not a brand font", c[1].trim())));
        }
    }
    GateReport::from(f, "This artwork")
}

pub fn check_raster(brand: &BrandStandards, bytes: &[u8], strict: Strictness) -> GateReport {
    check_raster_as(brand, bytes, strict, ImageRole::Unknown)
}

pub fn check_raster_as(brand: &BrandStandards, bytes: &[u8], strict: Strictness, role: ImageRole) -> GateReport {
    let Ok(img) = image::load_from_memory(bytes) else {
        return GateReport::from(vec![Finding::error("asset.image.corrupt", "image could not be decoded")], "This image");
    };
    let mut f = Vec::new();
    if img.width() < 64 || img.height() < 64 {
        f.push(Finding::warn("asset.image.small", format!("only {}×{} px", img.width(), img.height())));
    }
    let small = img.thumbnail(64, 64).to_rgba8();
    let pal = palette(brand);
    let (mut total, mut off) = (0u32, 0u32);
    for p in small.pixels() {
        if p[3] < 128 {
            continue;
        }
        total += 1;
        let (_, d) = nearest(&pal, lab([p[0] as f64 / 255.0, p[1] as f64 / 255.0, p[2] as f64 / 255.0]));
        if d > 20.0 {
            off += 1;
        }
    }
    if total > 0 {
        let share = off as f64 / total as f64;
        let msg = format!("{:.0}% of the image is far from the brand palette", share * 100.0);
        match strict {
            Strictness::Exact if share > 0.25 => f.push(Finding::error("brand.color.off_palette", msg)),
            Strictness::Loose if share > 0.6 => f.push(Finding::warn("brand.color.off_palette", format!("{msg}; consider a brand-colour grade"))),
            _ => {}
        }
    }
    f.extend(content_findings(&img, role));
    GateReport::from(f, "This image")
}

// ------------------------------------------------------------------ content / detail

/// Measurements of how much is actually in an image (on a ≤160 px copy).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageStats {
    /// Share of pixels in the single most common colour (5-bit bins).
    pub top1: f64,
    /// Share of pixels in the six most common colours: high for flat graphics.
    pub top6: f64,
    /// Share of pixels on a hard edge (luma step > 0.08 to a neighbour).
    pub edges: f64,
    /// Share of pixels with local structure (|Laplacian| of luma > 0.04):
    /// zero for flat fills and smooth gradients, high for photos.
    pub detail: f64,
    /// Distinct 5-bit colours with at least 0.05% of the pixels.
    pub colours: usize,
}

/// What an image looks like, regardless of what it was meant to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looks {
    /// (Nearly) one flat colour.
    Blank,
    /// A smooth gradient or blur with no shapes or texture in it.
    Gradient,
    /// A few flat colours with crisp edges: icon, logo, flat illustration.
    Graphic,
    /// Continuous tone with detail everywhere: a photo or painterly image.
    Photo,
}

pub fn image_stats(img: &image::DynamicImage) -> ImageStats {
    let small = img.resize(160, 160, image::imageops::FilterType::Triangle).to_rgba8();
    let (w, h) = (small.width() as usize, small.height() as usize);
    let n = (w * h).max(1);
    // Composite on white so transparent icons have edges where their shapes end.
    let px: Vec<[f64; 3]> = small
        .pixels()
        .map(|p| {
            let a = p[3] as f64 / 255.0;
            [0, 1, 2].map(|i| (p[i] as f64 / 255.0) * a + (1.0 - a))
        })
        .collect();
    let luma: Vec<f64> = px.iter().map(|c| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).collect();
    let mut bins = std::collections::HashMap::<u32, usize>::new();
    for c in &px {
        let q = |v: f64| ((v * 31.0).round() as u32).min(31);
        *bins.entry(q(c[0]) << 10 | q(c[1]) << 5 | q(c[2])).or_default() += 1;
    }
    let mut counts: Vec<usize> = bins.values().copied().collect();
    counts.sort_unstable_by(|a, b| b.cmp(a));
    let top1 = counts.first().copied().unwrap_or(0) as f64 / n as f64;
    let top6 = counts.iter().take(6).sum::<usize>() as f64 / n as f64;
    let colours = counts.iter().filter(|c| **c as f64 >= n as f64 * 0.0005).count();
    let at = |x: usize, y: usize| luma[y * w + x];
    let (mut edges, mut detail) = (0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let l = at(x, y);
            let step = [(x + 1 < w).then(|| at(x + 1, y)), (y + 1 < h).then(|| at(x, y + 1))].into_iter().flatten().map(|v| (v - l).abs()).fold(0.0, f64::max);
            if step > 0.08 {
                edges += 1;
            }
            if x > 0 && y > 0 && x + 1 < w && y + 1 < h {
                let lap = (4.0 * l - at(x - 1, y) - at(x + 1, y) - at(x, y - 1) - at(x, y + 1)).abs();
                if lap > 0.04 {
                    detail += 1;
                }
            }
        }
    }
    ImageStats { top1, top6, edges: edges as f64 / n as f64, detail: detail as f64 / n as f64, colours }
}

pub fn classify(s: &ImageStats) -> Looks {
    if s.top1 >= 0.97 || (s.colours <= 2 && s.edges < 0.002) {
        Looks::Blank
    } else if s.edges < 0.01 && s.detail < 0.01 {
        Looks::Gradient
    } else if s.top6 >= 0.85 {
        Looks::Graphic
    } else {
        Looks::Photo
    }
}

/// Shape complexity of the foreground (pixels clearly unlike the background):
/// (boundary pixels ÷ √area, number of foreground colours). A filled circle
/// scores ≈3.2, a square 4, a drawn pictogram (strokes, holes, parts) 8+.
fn foreground_shape(img: &image::DynamicImage) -> Option<(f64, usize)> {
    let small = img.resize(160, 160, image::imageops::FilterType::Triangle).to_rgba8();
    let (w, h) = (small.width() as usize, small.height() as usize);
    let col = |x: usize, y: usize| {
        let p = small.get_pixel(x as u32, y as u32);
        let a = p[3] as f64 / 255.0;
        lab([0, 1, 2].map(|i| (p[i] as f64 / 255.0) * a + (1.0 - a)))
    };
    // Background: the average border colour.
    let mut border = Vec::new();
    for x in 0..w {
        border.push(col(x, 0));
        border.push(col(x, h - 1));
    }
    for y in 0..h {
        border.push(col(0, y));
        border.push(col(w - 1, y));
    }
    let k = border.len() as f64;
    let bg = border.iter().fold([0.0; 3], |a, c| [a[0] + c[0] / k, a[1] + c[1] / k, a[2] + c[2] / k]);
    let fg: Vec<bool> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| delta_e(col(x, y), bg) > 15.0).collect();
    let area = fg.iter().filter(|v| **v).count();
    if area < 16 {
        return None;
    }
    let is = |x: isize, y: isize| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && fg[y as usize * w + x as usize];
    let mut boundary = 0usize;
    let mut fills: Vec<[f64; 3]> = Vec::new();
    for y in 0..h as isize {
        for x in 0..w as isize {
            if !is(x, y) {
                continue;
            }
            let edge = !is(x - 1, y) || !is(x + 1, y) || !is(x, y - 1) || !is(x, y + 1);
            if edge {
                boundary += 1;
            } else {
                // Interior colours (edges are anti-aliased blends).
                let c = col(x as usize, y as usize);
                if !fills.iter().any(|f| delta_e(*f, c) < 12.0) {
                    fills.push(c);
                }
            }
        }
    }
    Some((boundary as f64 / (area as f64).sqrt(), fills.len().max(1)))
}

/// Placeholder / low-detail findings for what the image is meant to be.
fn content_findings(img: &image::DynamicImage, role: ImageRole) -> Vec<Finding> {
    if role == ImageRole::Layout {
        return vec![];
    }
    let s = image_stats(img);
    let looks = classify(&s);
    let pct = |v: f64| format!("{:.1}%", v * 100.0);
    let what = match role {
        ImageRole::Photo => "photo",
        ImageRole::Illustration => "illustration",
        ImageRole::Icon => "icon",
        ImageRole::Texture => "texture",
        ImageRole::Logo => "logo",
        ImageRole::Unknown | ImageRole::Layout => "image",
    };
    let mut f = Vec::new();
    match looks {
        Looks::Blank => f.push(Finding::error(
            "quality.placeholder",
            format!("the {what} is a single flat colour with nothing in it, which reads as a placeholder; make it again with a clear subject"),
        )),
        Looks::Gradient if role == ImageRole::Texture => f.push(Finding::review(
            "quality.texture.flat",
            format!("the texture is a smooth blend with no visible grain or pattern (detail {}); it adds nothing over a flat brand colour", pct(s.detail)),
        )),
        Looks::Gradient => f.push(Finding::error(
            "quality.placeholder",
            format!(
                "the {what} is a smooth colour gradient with no subject, shapes or texture (edges {}, detail {}), which reads as a placeholder; make it again with a clear subject",
                pct(s.edges),
                pct(s.detail)
            ),
        )),
        Looks::Graphic if role == ImageRole::Photo => f.push(Finding::review(
            "quality.not_photo",
            format!("this was asked for as a photo but looks like a flat graphic ({} of it in six flat colours); check it's what you wanted", pct(s.top6)),
        )),
        _ => {}
    }
    if role == ImageRole::Icon && looks != Looks::Blank && looks != Looks::Gradient {
        if let Some((complexity, fills)) = foreground_shape(img) {
            if complexity < 5.0 && fills <= 1 {
                f.push(Finding::review(
                    "quality.icon.too_simple",
                    "the icon is one plain shape (a filled circle or box) that doesn't show what it stands for; make it again as a drawn pictogram",
                ));
            }
        }
    }
    f
}

pub fn check_pdf(bytes: &[u8]) -> GateReport {
    let mut f = Vec::new();
    if !bytes.starts_with(b"%PDF-") {
        f.push(Finding::error("asset.pdf.invalid", "not a PDF file"));
    } else {
        let s = String::from_utf8_lossy(bytes);
        if !s.contains("/TrimBox") {
            f.push(Finding::warn("print.trim_box", "no TrimBox: printers may not know where to cut"));
        }
        if s.contains("/JavaScript") || s.contains("/JS ") || s.contains("/Launch") {
            f.push(Finding::error("asset.pdf.active_content", "PDF contains scripts or launch actions"));
        }
    }
    GateReport::from(f, "This PDF")
}

/// Email HTML uses inline styles by necessity; colours and fonts still must be brand.
pub fn check_html(brand: &BrandStandards, html: &str) -> GateReport {
    let mut f = Vec::new();
    let lower = html.to_ascii_lowercase();
    if lower.contains("<script") || lower.contains("javascript:") {
        f.push(Finding::error("asset.html.active_content", "HTML contains scripts"));
    }
    let styles: String = regex::Regex::new(r#"style="([^"]*)""#).unwrap().captures_iter(html).map(|c| format!("x{{{}}}", c[1].replace("&#39;", "'").replace("&quot;", "\""))).collect();
    f.extend(crate::lint_css(brand, &styles));
    GateReport::from(f, "This email design")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_gate() {
        let b = BrandStandards::default();
        let good = r##"<svg><rect fill="#c2502a"/><text font-family="Plus Jakarta Sans">Hi</text></svg>"##;
        assert!(check_svg(&b, good, Strictness::Exact).passed);
        let near = r##"<svg><rect fill="#cc5a34"/></svg>"##;
        let r = check_svg(&b, near, Strictness::Exact);
        assert!(r.passed && r.findings.iter().any(|f| f.rule == "brand.color.near_palette"));
        let bad = r##"<svg onload="x()"><rect fill="#00ff00"/><text font-family="Papyrus">x</text></svg>"##;
        let r = check_svg(&b, bad, Strictness::Exact);
        assert!(!r.passed && r.findings.len() >= 3, "{r:?}");
    }

    fn png(img: &image::RgbaImage) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    /// Deterministic pseudo-random noise in [-1, 1].
    fn noise(i: u32) -> f64 {
        let mut x = i.wrapping_mul(2_654_435_761) ^ 0x9e37_79b9;
        x ^= x >> 15;
        x = x.wrapping_mul(0x85eb_ca6b);
        x ^= x >> 13;
        (x % 2001) as f64 / 1000.0 - 1.0
    }

    /// A brand-coloured flat graphic: terracotta disc and bars on surface.
    fn on_brand_graphic(fill: [u8; 3]) -> image::RgbaImage {
        image::RgbaImage::from_fn(128, 128, |x, y| {
            let (dx, dy) = (x as f64 - 64.0, y as f64 - 52.0);
            if dx * dx + dy * dy < 900.0 || (y > 96 && y < 104 && x > 20 && x < 108) {
                image::Rgba([fill[0], fill[1], fill[2], 255])
            } else {
                image::Rgba([250, 248, 244, 255])
            }
        })
    }

    #[test]
    fn raster_gate() {
        let b = BrandStandards::default();
        let on = png(&on_brand_graphic([194, 80, 42]));
        assert!(check_raster(&b, &on, Strictness::Exact).passed);
        let off = png(&on_brand_graphic([0, 200, 0]));
        let mut green = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 200, 0, 255]));
        for (x, y, p) in green.enumerate_pixels_mut() {
            if (x / 16 + y / 16) % 2 == 0 {
                *p = image::Rgba([0, 120, 40, 255]);
            }
        }
        assert!(!check_raster(&b, &png(&green), Strictness::Exact).passed);
        assert!(check_raster(&b, &png(&green), Strictness::Loose).passed, "photos only get a note");
        let r = check_raster(&b, &off, Strictness::Loose);
        assert!(r.passed && !r.needs_review, "{r:?}");
    }

    /// The auditor's junk: a flat orange gradient filed as a "golden hour
    /// bouldering" photo, and a single blue circle as a "chalk bag icon".
    #[test]
    fn placeholder_images_are_caught() {
        let b = BrandStandards::default();
        let gradient = image::RgbaImage::from_fn(512, 512, |x, y| {
            let t = (x + y) as f64 / 1022.0;
            image::Rgba([255, (138.0 + 69.0 * t) as u8, (61.0 + 61.0 * t) as u8, 255])
        });
        let stats = image_stats(&image::DynamicImage::ImageRgba8(gradient.clone()));
        assert_eq!(classify(&stats), Looks::Gradient, "{stats:?}");
        for role in [ImageRole::Photo, ImageRole::Unknown, ImageRole::Illustration] {
            let r = check_raster_as(&b, &png(&gradient), Strictness::Loose, role);
            assert!(!r.passed && r.findings.iter().any(|f| f.rule == "quality.placeholder"), "{role:?}: {r:?}");
        }
        let blank = image::RgbaImage::from_pixel(256, 256, image::Rgba([194, 80, 42, 255]));
        let r = check_raster_as(&b, &png(&blank), Strictness::Exact, ImageRole::Logo);
        assert!(!r.passed && r.findings.iter().any(|f| f.rule == "quality.placeholder"), "a blank fill is never a finished asset");

        let circle = image::RgbaImage::from_fn(256, 256, |x, y| {
            let (dx, dy) = (x as f64 - 128.0, y as f64 - 128.0);
            if dx * dx + dy * dy < 90.0 * 90.0 { image::Rgba([43, 74, 203, 255]) } else { image::Rgba([255, 255, 255, 0]) }
        });
        let r = check_raster_as(&b, &png(&circle), Strictness::Loose, ImageRole::Icon);
        assert!(r.passed && r.needs_review, "{r:?}");
        assert!(r.findings.iter().any(|f| f.rule == "quality.icon.too_simple"));
        assert!(r.summary.contains("closer look"), "{}", r.summary);
        assert_eq!(r.status("final"), "review", "serious findings are never filed as final");
        assert_eq!(r.status("review"), "review");
    }

    #[test]
    fn real_photo_and_simple_icon_pass() {
        let b = BrandStandards::default();
        // Photo-like: sky gradient, a noisy rock face with cracks, a figure.
        let photo = image::RgbaImage::from_fn(480, 320, |x, y| {
            let n = noise(y * 480 + x);
            let ridge = 150.0 + 40.0 * ((x as f64) / 37.0).sin() + 15.0 * ((x as f64) / 11.0).cos();
            let (r, g, bl) = if (y as f64) < ridge {
                (240.0 - y as f64 * 0.3, 170.0 + y as f64 * 0.1, 120.0 + y as f64 * 0.2)
            } else {
                let crack = if (x as i32 * 7 + y as i32 * 3) % 41 < 2 { -60.0 } else { 0.0 };
                (120.0 + crack, 105.0 + crack, 95.0 + crack)
            };
            let figure = (220..236).contains(&x) && (180..250).contains(&y);
            let (r, g, bl) = if figure { (40.0, 50.0, 90.0) } else { (r, g, bl) };
            let k = if (y as f64) < ridge { 6.0 } else { 28.0 };
            let c = |v: f64| (v + n * k).clamp(0.0, 255.0) as u8;
            image::Rgba([c(r), c(g), c(bl), 255])
        });
        let stats = image_stats(&image::DynamicImage::ImageRgba8(photo.clone()));
        assert_eq!(classify(&stats), Looks::Photo, "{stats:?}");
        let r = check_raster_as(&b, &png(&photo), Strictness::Loose, ImageRole::Photo);
        assert!(r.passed && !r.needs_review, "{r:?}");

        // A simple but real pictogram: a chalk bag (outlined body, rim band,
        // drawstring, chalk dots) on a transparent ground.
        let icon = image::RgbaImage::from_fn(256, 256, |x, y| {
            let (x, y) = (x as i32, y as i32);
            let ink = image::Rgba([27, 26, 23, 255]);
            let accent = image::Rgba([194, 80, 42, 255]);
            let clear = image::Rgba([255, 255, 255, 0]);
            let body_out = (70..186).contains(&x) && (80..220).contains(&y);
            let body_in = (82..174).contains(&x) && (92..208).contains(&y);
            let rim = (60..196).contains(&x) && (64..84).contains(&y);
            let string = (x - 128).abs() < 4 && (30..64).contains(&y);
            let dot = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) < 64;
            if rim || string {
                accent
            } else if (body_out && !body_in) || dot(110, 150) || dot(146, 170) || dot(128, 125) {
                ink
            } else {
                clear
            }
        });
        let stats = image_stats(&image::DynamicImage::ImageRgba8(icon.clone()));
        assert_eq!(classify(&stats), Looks::Graphic, "judged as a graphic, not a low-detail photo: {stats:?}");
        for role in [ImageRole::Icon, ImageRole::Unknown] {
            let r = check_raster_as(&b, &png(&icon), Strictness::Exact, role);
            assert!(r.passed && !r.needs_review, "{role:?}: {r:?}");
        }
    }

    #[test]
    fn fonts_and_old_logos_need_review() {
        let mut b = BrandStandards::default();
        let r = GateReport::from(vec![], "This card").with(font_fallback(&["Fraunces".into()]), "This card");
        assert!(r.passed && r.needs_review && r.findings[0].rule == "print.font.fallback");
        assert!(font_fallback(&[]).is_none());
        assert!(outdated_logo(&b, "business_card", Some(1)).is_none(), "no logo change recorded");
        b.logo.changed_at_version = Some(4);
        assert!(outdated_logo(&b, "business_card", Some(3)).is_some_and(|f| f.review));
        assert!(outdated_logo(&b, "business_card", Some(4)).is_none());
        assert!(outdated_logo(&b, "image", Some(1)).is_none(), "photos don't carry the logo");
    }

    #[test]
    fn pdf_gate() {
        assert!(!check_pdf(b"hello").passed);
        assert!(!check_pdf(b"%PDF-1.7 /TrimBox /JavaScript").passed);
        assert!(check_pdf(b"%PDF-1.7 /TrimBox").passed);
    }
}

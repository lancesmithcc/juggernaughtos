//! Brand icon sets: GPT Image draws one sprite sheet (up to 12 icons on a grid),
//! and this turns it into a clean, brand-exact set: background keyed out, every
//! pixel snapped to the brand's icon colours, each icon trimmed and re-centred,
//! traced to vector, and filed as one sprite (`<symbol id="icon-NAME">`) with a
//! light/dark contact sheet as its preview. The whole set downloads as a zip of
//! SVG and PNG files built from the sprite.

use image::{imageops, Rgba, RgbaImage};
use jugg_brand::BrandStandards;
use serde::{Deserialize, Serialize};

/// Most icons one sheet holds; past this GPT Image loses consistency.
pub const MAX_PER_SHEET: usize = 12;
/// Master size of each cut icon.
const MASTER: u32 = 512;
/// Empty margin around each icon on its square canvas (2 px on a 24 px grid).
const PAD: f32 = 2.0 / 24.0;
/// PNG sizes in the download.
pub const PNG_SIZES: [u32; 4] = [24, 48, 96, 512];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconSpec {
    pub name: String,
    pub depicts: String,
    #[serde(default)]
    pub row: u32,
    #[serde(default)]
    pub col: u32,
}

/// What the sheet should hold; stored with the image request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetPlan {
    pub cols: u32,
    pub rows: u32,
    /// "square" | "landscape"
    pub shape: String,
    pub icons: Vec<IconSpec>,
    /// #rrggbb
    pub stroke: String,
    pub accent: String,
    /// line | filled | duotone
    pub style: String,
    /// Add these icons to an existing set (its asset id) instead of making a new one.
    #[serde(default)]
    pub extends: Option<String>,
}

fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_matches('-').chars().take(40).collect::<String>();
    if s.is_empty() { "icon".into() } else { s }
}

/// "name: what it depicts" entries, separated by ";" or new lines. Names become
/// unique slugs; a bare entry is its own subject.
pub fn parse_icons(text: &str) -> Vec<IconSpec> {
    let mut out: Vec<IconSpec> = Vec::new();
    for raw in text.split([';', '\n']).map(str::trim).filter(|r| !r.is_empty()) {
        let (name, depicts) = match raw.split_once(':') {
            Some((n, d)) if !d.trim().is_empty() => (n, d.trim()),
            _ => (raw.trim_end_matches(':'), raw.trim_end_matches(':')),
        };
        let depicts: String = depicts.trim().trim_end_matches('.').chars().filter(|c| !c.is_control()).take(120).collect();
        let base = slug(name);
        let mut name = base.clone();
        let mut n = 2;
        while out.iter().any(|i| i.name == name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        out.push(IconSpec { name, depicts, row: 0, col: 0 });
    }
    out
}

/// Columns × rows with the fewest empty cells, at most 4 columns.
/// Every sheet is the same: 4 columns × 3 rows of equal cells on a 1536×1024
/// canvas, whatever the count (unused cells stay empty). One geometry means every
/// set, and every icon added later, is drawn at the same cell and optical size.
pub fn grid_for(_n: usize) -> (u32, u32, &'static str) {
    (SHEET_COLS, SHEET_ROWS, "landscape")
}

pub const SHEET_COLS: u32 = 4;
pub const SHEET_ROWS: u32 = 3;

/// The brand's icon style word, read from its written icon style.
fn style_of(icon_style: &str) -> &'static str {
    let s = icon_style.to_lowercase();
    if s.contains("second tone") || s.contains("duotone") || s.contains(" fill") {
        "duotone"
    } else if s.contains("solid") || s.contains("filled") || s.contains("glyph") {
        "filled"
    } else {
        "line"
    }
}

pub fn plan(brand: &BrandStandards, mut icons: Vec<IconSpec>) -> SheetPlan {
    icons.truncate(MAX_PER_SHEET);
    let (cols, rows, shape) = grid_for(icons.len());
    for (k, i) in icons.iter_mut().enumerate() {
        i.row = k as u32 / cols;
        i.col = k as u32 % cols;
    }
    let stroke = brand.color("ink").unwrap_or("#1b1a17").to_ascii_uppercase();
    let accent = brand.color("accent").or(brand.color("primary")).unwrap_or("#c2502a").to_ascii_uppercase();
    SheetPlan { cols, rows, shape: shape.into(), icons, stroke, accent, style: style_of(&brand.imagery.icon_style_or_default()).into(), extends: None }
}

/// The GPT Image prompt for the sheet. Equal cells, wide gutters and one flat
/// white background, so the sheet cuts cleanly; no text anywhere.
pub fn sheet_prompt(brand: &BrandStandards, p: &SheetPlan) -> String {
    let (w, h) = if p.shape == "landscape" { (1536, 1024) } else { (1024, 1024) };
    let mut rows = Vec::new();
    for r in 0..p.rows {
        let cells: Vec<&IconSpec> = p.icons.iter().filter(|i| i.row == r).collect();
        if cells.is_empty() {
            continue;
        }
        let items: Vec<String> = cells.iter().map(|i| format!("{}) {}", i.col + 1, i.depicts)).collect();
        let tail = if (cells.len() as u32) < p.cols { format!(" (the last {} cell(s) of this row stay empty)", p.cols as usize - cells.len()) } else { String::new() };
        rows.push(format!("Row {}: {}{tail}.", r + 1, items.join("; ")));
    }
    let who = match brand.tagline.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => format!("{} ({})", brand.name, t.trim_end_matches('.')),
        None => brand.name.clone(),
    };
    let colour = match p.style.as_str() {
        "duotone" => format!("strokes in {} and one flat fill shape per icon in {}, nothing else", p.stroke, p.accent),
        "filled" => format!("glyphs in {} with at most one small {} detail per icon, nothing else", p.stroke, p.accent),
        _ => format!("strokes in {} only; a single small {} detail is allowed in at most a third of the icons", p.stroke, p.accent),
    };
    format!(
        "A sprite sheet of {n} matching icons for {who}, one consistent family.\n\
         Layout: exactly {cols} columns by {rows_n} rows of equal cells on a {w}x{h} canvas. Each icon is centred in its cell and fills about 55% of it, \
         with wide empty gutters between cells. Nothing touches or crosses a cell edge. No grid lines, borders, frames, boxes, circles behind icons, labels or numbers.\n\
         {list}\n\
         Style: {style}. Flat front view, simple geometric construction, the same corner radius, stroke weight, level of detail and optical size in every icon; \
         each must read clearly at 24 px.\n\
         Colour: {colour}. Background: one perfectly flat #FFFFFF across the whole canvas, no paper texture, no vignette, no shadow, no gradient.\n\
         No text, letters, numbers, words, logos, watermarks or signatures anywhere. No 3D, no shading, no glow, no photographic detail.",
        n = p.icons.len(),
        cols = p.cols,
        rows_n = p.rows,
        list = rows.join("\n"),
        style = brand.imagery.icon_style_or_default(),
    )
}

// ------------------------------------------------------------------ cutting

fn hex_rgb(h: &str) -> [f32; 3] {
    let h = h.trim_start_matches('#');
    let v = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32;
    [v(0), v(2), v(4)]
}

/// One icon cut from the sheet.
#[derive(Debug, Clone)]
pub struct CutIcon {
    pub name: String,
    pub depicts: String,
    /// 512 px master, transparent, colours snapped to the plan's.
    pub image: RgbaImage,
    /// Share of the master that is ink: the icon's visual weight.
    pub coverage: f32,
}

/// Each pixel as one brand colour laid over the background at some coverage:
/// (alpha 0..1, colour index, residual distance from any such blend).
fn unmix(px: [f32; 3], bg: [f32; 3], palette: &[[f32; 3]]) -> (f32, usize, f32) {
    let d = [px[0] - bg[0], px[1] - bg[1], px[2] - bg[2]];
    let mut best = (0.0, 0, f32::INFINITY);
    for (i, p) in palette.iter().enumerate() {
        let v = [p[0] - bg[0], p[1] - bg[1], p[2] - bg[2]];
        let vv = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).max(1.0);
        let t = ((d[0] * v[0] + d[1] * v[1] + d[2] * v[2]) / vv).clamp(0.0, 1.0);
        let res = (d[0] - t * v[0]).abs() + (d[1] - t * v[1]).abs() + (d[2] - t * v[2]).abs();
        if res < best.2 {
            best = (t, i, res);
        }
    }
    best
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

/// Cut positions: the emptiest column (or row) near each expected cell edge.
fn splits(profile: &[u32], n: u32) -> Vec<usize> {
    let size = profile.len();
    let step = size as f32 / n as f32;
    let mut cuts = vec![0];
    for k in 1..n {
        let lo = ((step * k as f32 - step / 3.0) as usize).min(size - 1);
        let hi = ((step * k as f32 + step / 3.0) as usize).clamp(lo + 1, size);
        let window = &profile[lo..hi];
        let m = *window.iter().min().unwrap_or(&0);
        let tol = m + (m / 20).max(1);
        let idx: Vec<usize> = window.iter().enumerate().filter(|(_, v)| **v <= tol).map(|(i, _)| i).collect();
        cuts.push(lo + idx.get(idx.len() / 2).copied().unwrap_or(0));
    }
    cuts.push(size);
    cuts
}

/// Cut a sprite sheet into the plan's icons. Returns the icons and plain-words
/// problems (empty cell, cut off by its cell, much heavier or lighter than the rest,
/// colours far from the brand's).
pub fn cut(sheet: &[u8], p: &SheetPlan) -> Result<(Vec<CutIcon>, Vec<String>), String> {
    let img = image::load_from_memory(sheet).map_err(|_| "That isn't an image we can read.".to_string())?.to_rgb8();
    let (w, h) = img.dimensions();
    if w < 64 || h < 64 {
        return Err("That image is too small to be a sprite sheet.".into());
    }
    // The flat sheet background: median of a thin border band.
    let band = (w.min(h) / 50).max(2);
    let mut border: Vec<[u8; 3]> = Vec::new();
    for (x, y, px) in img.enumerate_pixels() {
        if x < band || y < band || x >= w - band || y >= h - band {
            border.push(px.0);
        }
    }
    let median = |c: usize| {
        let mut v: Vec<u8> = border.iter().map(|p| p[c]).collect();
        v.sort_unstable();
        v[v.len() / 2] as f32
    };
    let bg = [median(0), median(1), median(2)];
    let palette = [hex_rgb(&p.stroke), hex_rgb(&p.accent)];
    let (wu, hu) = (w as usize, h as usize);
    let mut alpha = vec![0f32; wu * hu];
    let mut label = vec![0u8; wu * hu];
    let mut resid = vec![0f32; wu * hu];
    for (x, y, px) in img.enumerate_pixels() {
        let f = [px.0[0] as f32, px.0[1] as f32, px.0[2] as f32];
        let i = y as usize * wu + x as usize;
        let noise = (f[0] - bg[0]).abs().max((f[1] - bg[1]).abs()).max((f[2] - bg[2]).abs()) < 12.0;
        let (t, l, r) = unmix(f, bg, &palette);
        alpha[i] = if noise { 0.0 } else { t };
        label[i] = l as u8;
        resid[i] = r;
    }
    let ink = |x: usize, y: usize| alpha[y * wu + x] > 0.5;
    let col_profile: Vec<u32> = (0..wu).map(|x| (0..hu).filter(|&y| ink(x, y)).count() as u32).collect();
    let row_profile: Vec<u32> = (0..hu).map(|y| (0..wu).filter(|&x| ink(x, y)).count() as u32).collect();
    let xs = splits(&col_profile, p.cols);
    let ys = splits(&row_profile, p.rows);

    let mut icons = Vec::new();
    let mut problems = Vec::new();
    for spec in &p.icons {
        let (x0, x1, y0, y1) = (xs[spec.col as usize], xs[spec.col as usize + 1], ys[spec.row as usize], ys[spec.row as usize + 1]);
        // Rows/columns need a couple of ink pixels to count (ignores specks).
        let rows_on: Vec<usize> = (y0..y1).filter(|&y| (x0..x1).filter(|&x| ink(x, y)).count() >= 2).collect();
        let cols_on: Vec<usize> = (x0..x1).filter(|&x| (y0..y1).filter(|&y| ink(x, y)).count() >= 2).collect();
        let (Some(&by0), Some(&by1), Some(&bx0), Some(&bx1)) = (rows_on.first(), rows_on.last(), cols_on.first(), cols_on.last()) else {
            problems.push(format!("“{}” came out empty; draw the set again", spec.depicts));
            continue;
        };
        let (by1, bx1) = (by1 + 1, bx1 + 1);
        if by0 <= y0 + 1 || bx0 <= x0 + 1 || by1 >= y1 - 1 || bx1 >= x1 - 1 {
            problems.push(format!("“{}” runs into the edge of its cell (cut off, or touching a neighbour)", spec.depicts));
        }
        let (bw, bh) = ((bx1 - bx0) as u32, (by1 - by0) as u32);
        let side = ((bw.max(bh) as f32) / (1.0 - 2.0 * PAD)).round() as u32;
        let (ox, oy) = ((side - bw) / 2, (side - bh) / 2);
        let mut canvas = RgbaImage::new(side, side);
        let (mut seen, mut off) = (0u32, 0u32);
        for y in by0..by1 {
            for x in bx0..bx1 {
                let i = y * wu + x;
                let a = alpha[i];
                if a <= 0.0 {
                    continue;
                }
                if a > 0.3 {
                    seen += 1;
                    if resid[i] > 60.0 {
                        off += 1;
                    }
                }
                let c = palette[label[i] as usize];
                canvas.put_pixel(ox + (x - bx0) as u32, oy + (y - by0) as u32, Rgba([c[0] as u8, c[1] as u8, c[2] as u8, (a * 255.0).round() as u8]));
            }
        }
        if seen > 0 && off as f32 / seen as f32 > 0.08 {
            problems.push(format!("“{}” has colours far from the brand's (they were corrected; check it)", spec.depicts));
        }
        let mut image = imageops::resize(&canvas, MASTER, MASTER, imageops::FilterType::Lanczos3);
        // Resampling blends neighbours: snap colour back to the nearest brand colour, keep the soft alpha.
        for px in image.pixels_mut().filter(|px| px.0[3] > 0) {
            let f = [px.0[0] as f32, px.0[1] as f32, px.0[2] as f32];
            let c = palette.iter().min_by(|a, b| dist(f, **a).total_cmp(&dist(f, **b))).copied().unwrap_or(palette[0]);
            px.0 = [c[0] as u8, c[1] as u8, c[2] as u8, px.0[3]];
        }
        let coverage = image.pixels().filter(|px| px.0[3] > 127).count() as f32 / (MASTER * MASTER) as f32;
        icons.push(CutIcon { name: spec.name.clone(), depicts: spec.depicts.clone(), image, coverage });
    }
    if icons.len() >= 3 {
        let mut cov: Vec<f32> = icons.iter().map(|i| i.coverage).collect();
        cov.sort_by(|a, b| a.total_cmp(b));
        let med = cov[cov.len() / 2];
        for i in &icons {
            let r = i.coverage / med.max(1e-6);
            if !(0.4..=2.5).contains(&r) {
                problems.push(format!("“{}” looks {} than the rest of the set", i.depicts, if r > 1.0 { "much heavier" } else { "much lighter" }));
            }
        }
    }
    Ok((icons, problems))
}

// ------------------------------------------------------------------ vector + files

fn png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Trace one icon in exactly the plan's two colours; returns the SVG's inner
/// markup on a 512 viewBox with the stroke colour as `currentColor` and the accent
/// as `var(--icon-accent, #hex)`, so CSS can recolour the set.
pub fn trace(icon: &CutIcon, p: &SheetPlan) -> Result<String, String> {
    let mut settings = vectorverter_core::Preset::Logo.settings();
    settings.palette = Some(vec![p.stroke.to_ascii_lowercase(), p.accent.to_ascii_lowercase()]);
    settings.background = vectorverter_core::Background::Keep;
    let out = vectorverter_core::trace_rgba(&icon.image, &settings).map_err(|e| format!("couldn't trace “{}”: {e}", icon.depicts))?;
    Ok(recolour(&inner(&out.svg), p))
}

/// The markup between `<svg …>` and `</svg>`.
fn inner(svg: &str) -> String {
    let start = svg.find("<svg").and_then(|i| svg[i..].find('>').map(|j| i + j + 1)).unwrap_or(0);
    let end = svg.rfind("</svg>").unwrap_or(svg.len());
    svg[start..end].trim().to_string()
}

fn recolour(markup: &str, p: &SheetPlan) -> String {
    // Placeholders first, so the accent's own hex inside its var() isn't replaced again.
    let mut s = markup.to_string();
    for (hex, mark) in [(p.stroke.as_str(), "\u{1}S\u{1}"), (p.accent.as_str(), "\u{1}A\u{1}")] {
        for form in [hex.to_ascii_lowercase(), hex.to_ascii_uppercase()] {
            s = s.replace(&form, mark);
        }
    }
    s.replace("\u{1}S\u{1}", "currentColor").replace("\u{1}A\u{1}", &format!("var(--icon-accent, {})", p.accent))
}

/// One `<symbol>` per icon. `inner` markup is ours (traced), names are slugs.
pub fn sprite(icons: &[(String, String, String)], p: &SheetPlan) -> String {
    let symbols: Vec<String> = icons
        .iter()
        .map(|(name, depicts, inner)| format!("<symbol id=\"icon-{name}\" viewBox=\"0 0 {MASTER} {MASTER}\"><title>{}</title>{inner}</symbol>", xml_escape(depicts)))
        .collect();
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" data-icon-style=\"{}\" data-stroke=\"{}\" data-accent=\"{}\">\n{}\n</svg>\n",
        p.style,
        p.stroke,
        p.accent,
        symbols.join("\n")
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The symbols in a sprite: (name, title, inner markup).
pub fn symbols(sprite: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut rest = sprite;
    while let Some(i) = rest.find("<symbol id=\"icon-") {
        rest = &rest[i + 17..];
        let Some(q) = rest.find('"') else { break };
        let name = rest[..q].to_string();
        let Some(open_end) = rest.find('>') else { break };
        let Some(close) = rest.find("</symbol>") else { break };
        let body = &rest[open_end + 1..close];
        let (title, inner) = match (body.find("<title>"), body.find("</title>")) {
            (Some(a), Some(b)) if a < b => (body[a + 7..b].to_string(), body[b + 8..].to_string()),
            _ => (name.clone(), body.to_string()),
        };
        if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            out.push((name, title, inner));
        }
        rest = &rest[close..];
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// The plan a sprite was drawn with (style and colours), for redrawing or adding to it.
pub fn plan_of(sprite: &str, brand: &BrandStandards) -> SheetPlan {
    let mut p = plan(brand, vec![]);
    if let Some(v) = attr(sprite, "data-icon-style") {
        p.style = v.to_string();
    }
    if let Some(v) = attr(sprite, "data-stroke") {
        p.stroke = v.to_string();
    }
    if let Some(v) = attr(sprite, "data-accent") {
        p.accent = v.to_string();
    }
    p
}

/// A set's icons plus new ones (names kept unique), as one sprite in the set's style.
pub fn merged(base: &str, new: &[(String, String, String)], p: &SheetPlan) -> String {
    let mut all: Vec<(String, String, String)> = symbols(base).into_iter().map(|(n, t, i)| (n, unescape(&t), i)).collect();
    for (name, depicts, inner) in new {
        let mut name = name.clone();
        let mut k = 2;
        while all.iter().any(|(n, ..)| *n == name) {
            name = format!("{}-{k}", name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-'));
            k += 1;
        }
        all.push((name, depicts.clone(), inner.clone()));
    }
    sprite(&all, p)
}

/// The set without the named icons. `None` when nothing would be left.
pub fn without(base: &str, remove: &[String], p: &SheetPlan) -> Option<String> {
    let kept: Vec<(String, String, String)> = symbols(base).into_iter().filter(|(n, ..)| !remove.contains(n)).map(|(n, t, i)| (n, unescape(&t), i)).collect();
    (!kept.is_empty()).then(|| sprite(&kept, p))
}

fn attr<'a>(sprite: &'a str, key: &str) -> Option<&'a str> {
    let k = format!("{key}=\"");
    let i = sprite.find(&k)? + k.len();
    sprite[i..].find('"').map(|j| &sprite[i..i + j])
}

/// A standalone SVG for one icon, in the brand colours.
pub fn standalone(sprite: &str, inner: &str, title: &str) -> String {
    let stroke = attr(sprite, "data-stroke").unwrap_or("#1B1A17");
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {MASTER} {MASTER}\" width=\"24\" height=\"24\" style=\"color:{stroke}\" role=\"img\" aria-label=\"{}\">{inner}</svg>\n",
        xml_escape(title)
    )
}

/// Render an icon SVG to PNG: CSS variables and currentColor resolved to the
/// brand colours (renderers don't run CSS).
pub fn icon_png(sprite: &str, inner: &str, px: u32, stroke_override: Option<&str>) -> Result<Vec<u8>, String> {
    let stroke = stroke_override.or(attr(sprite, "data-stroke")).unwrap_or("#1B1A17");
    let accent = attr(sprite, "data-accent").unwrap_or("#C2502A");
    let flat = inner.replace("currentColor", stroke).replace(&format!("var(--icon-accent, {accent})"), accent);
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {MASTER} {MASTER}\" width=\"{MASTER}\" height=\"{MASTER}\">{flat}</svg>");
    jugg_print::png_fit(&svg, px).map_err(|e| e.to_string())
}

/// Every icon at 48 and 24 px on the brand's light surface and on its dark ink.
pub fn contact_sheet(sprite: &str, surface: &str, dark: &str, on_dark: &str) -> Result<Vec<u8>, String> {
    let icons = symbols(sprite);
    if icons.is_empty() {
        return Err("no icons".into());
    }
    let (cell, cols) = (120u32, icons.len().min(6) as u32);
    let rows = (icons.len() as u32).div_ceil(cols);
    let fill = |h: &str| {
        let c = hex_rgb(h);
        Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255])
    };
    let mut sheet = RgbaImage::from_pixel(cols * cell, rows * cell * 2, fill(surface));
    for y in rows * cell..rows * cell * 2 {
        for x in 0..cols * cell {
            sheet.put_pixel(x, y, fill(dark));
        }
    }
    for (k, (_, _, inner)) in icons.iter().enumerate() {
        let (r, c) = (k as u32 / cols, k as u32 % cols);
        for (half, top) in [(false, 0), (true, rows * cell)] {
            let stroke = if half { Some(on_dark) } else { None };
            for (size, dx, dy) in [(48u32, 16i64, 36i64), (24, 80, 48)] {
                let bytes = icon_png(sprite, inner, size, stroke)?;
                let im = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgba8();
                imageops::overlay(&mut sheet, &im, (c * cell) as i64 + dx, (top + r * cell) as i64 + dy);
            }
        }
    }
    png(&sheet)
}

/// Files for the download: svg/NAME.svg, png/SIZE/NAME.png, sprite.svg, README.txt.
pub fn download_files(sprite: &str, set_name: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut files = vec![("sprite.svg".to_string(), sprite.as_bytes().to_vec())];
    for (name, title, inner) in symbols(sprite) {
        files.push((format!("svg/{name}.svg"), standalone(sprite, &inner, &title).into_bytes()));
        for px in PNG_SIZES {
            files.push((format!("png/{px}/{name}.png"), icon_png(sprite, &inner, px, None)?));
        }
    }
    let readme = format!(
        "{set_name}\n\nsvg/      one file per icon; the stroke follows CSS `color`, the accent follows `--icon-accent`.\n\
         png/N/    transparent PNGs at N px, in the brand colours.\n\
         sprite.svg  every icon as <symbol id=\"icon-NAME\">: <svg width=\"24\" height=\"24\"><use href=\"sprite.svg#icon-NAME\"/></svg>\n\n\
         Drawn with GPT Image from the brand's icon style, then cleaned, recoloured to the brand palette and traced.\n"
    );
    files.push(("README.txt".into(), readme.into_bytes()));
    Ok(files)
}

// ------------------------------------------------------------------ zip (stored)

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A plain (uncompressed) zip archive. PNG and small SVG files gain little from
/// deflate, and this keeps the dependency list as it is.
pub fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let (crc, size, offset) = (crc32(data), data.len() as u32, out.len() as u32);
        let n = name.as_bytes();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]); // version, flags, stored, time, date (1980-01-01)
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(n);
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(n.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 12]); // extra, comment, disk, internal attrs, external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(n);
    }
    let (cd_offset, cd_size) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brand() -> BrandStandards {
        let mut b = BrandStandards::default();
        b.name = "Tidewater Bike Rescue".into();
        b
    }

    /// A synthetic 4×3 sheet: rings, houses and crosses in slightly drifted brand colours.
    fn sheet(p: &SheetPlan, broken: bool) -> Vec<u8> {
        let (w, h) = (1536u32, 1024u32);
        let mut im = RgbaImage::from_pixel(w, h, Rgba([254, 254, 252, 255]));
        let s = hex_rgb(&p.stroke);
        let a = hex_rgb(&p.accent);
        let ink = Rgba([(s[0] + 6.0).min(255.0) as u8, (s[1] + 5.0).min(255.0) as u8, s[2] as u8, 255]);
        let acc = Rgba([a[0] as u8, a[1] as u8, (a[2] + 6.0).min(255.0) as u8, 255]);
        let (cw, ch) = (w as f32 / 4.0, h as f32 / 3.0);
        for k in 0..12u32 {
            let (r, c) = (k / 4, k % 4);
            let (cx, cy) = ((c as f32 + 0.5) * cw + (k as f32 * 7.0 % 30.0) - 15.0, (r as f32 + 0.5) * ch + (k as f32 * 11.0 % 24.0) - 12.0);
            let rad = 80.0 + (k % 3) as f32 * 8.0;
            for y in 0..h {
                for x in 0..w {
                    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                    let d = (dx * dx + dy * dy).sqrt();
                    let px = match k % 3 {
                        0 if (d - rad).abs() < 9.0 => Some(ink),
                        0 if d < rad * 0.45 => Some(acc),
                        1 if dx.abs() < rad * 0.8 && dy.abs() < rad * 0.6 && (dx.abs() > rad * 0.8 - 18.0 || dy.abs() > rad * 0.6 - 18.0) => Some(ink),
                        1 if dx.abs() < rad * 0.3 && dy.abs() < rad * 0.3 => Some(acc),
                        2 if ((dx - dy).abs() < 12.0 || (dx + dy).abs() < 12.0) && dx.abs() < rad => Some(ink),
                        _ => None,
                    };
                    if let Some(px) = px {
                        im.put_pixel(x, y, px);
                    }
                }
            }
            if broken && k == 5 {
                for x in cx as u32..(cx + cw * 0.95) as u32 {
                    for y in cy as u32..cy as u32 + 14 {
                        im.put_pixel(x, y, ink);
                    }
                }
            }
        }
        png(&im).unwrap()
    }

    #[test]
    fn sets_grow_and_shrink_in_their_own_style() {
        let p = SheetPlan { style: "duotone".into(), stroke: "#112233".into(), accent: "#AA5500".into(), ..plan(&brand(), vec![]) };
        let base = sprite(&[("home".into(), "a house & garden".into(), "<path d=\"M0 0\"/>".into()), ("phone".into(), "a handset".into(), "<path d=\"M1 1\"/>".into())], &p);
        let grown = merged(&base, &[("home".into(), "another house".into(), "<path d=\"M2 2\"/>".into())], &p);
        let names: Vec<String> = symbols(&grown).into_iter().map(|(n, ..)| n).collect();
        assert_eq!(names, ["home", "phone", "home-2"]);
        assert!(grown.contains("a house &amp; garden") && !grown.contains("&amp;amp;"), "titles aren't escaped twice");
        let again = plan_of(&grown, &brand());
        assert_eq!((again.style.as_str(), again.stroke.as_str(), again.accent.as_str()), ("duotone", "#112233", "#AA5500"));
        let shrunk = without(&grown, &["phone".into()], &again).unwrap();
        assert_eq!(symbols(&shrunk).len(), 2);
        assert!(without(&shrunk, &["home".into(), "home-2".into()], &again).is_none());
    }

    fn twelve(b: &BrandStandards) -> SheetPlan {
        plan(b, parse_icons("Home: a house; phone: a handset; email: an envelope; pin: a map pin; hours: a clock; calendar; bike: a bicycle; wrench: a spanner; tyre: a tyre; van: a van; pay: a card; star: a star"))
    }

    #[test]
    fn parses_names_and_grids() {
        let i = parse_icons("Home Page: a house;\nhome page: another house\ncalendar");
        assert_eq!(i.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["home-page", "home-page-2", "calendar"]);
        assert_eq!(i[2].depicts, "calendar");
        // One sheet geometry for every set, so sizes match across sets and additions.
        assert_eq!(grid_for(12), (4, 3, "landscape"));
        assert_eq!(grid_for(9), (4, 3, "landscape"));
        assert_eq!(grid_for(2), (4, 3, "landscape"));
        let p = twelve(&brand());
        assert_eq!((p.cols, p.rows, p.icons[5].row, p.icons[5].col), (4, 3, 1, 1));
        let prompt = sheet_prompt(&brand(), &p);
        assert!(prompt.contains("4 columns by 3 rows") && prompt.contains("Row 2: 1) a clock; 2) calendar") && prompt.contains("No text"));
        assert!(prompt.contains(&p.stroke) && prompt.contains("#FFFFFF"));
    }

    #[test]
    fn cuts_a_clean_sheet_into_brand_exact_icons() {
        let b = brand();
        let p = twelve(&b);
        let (icons, problems) = cut(&sheet(&p, false), &p).unwrap();
        assert_eq!(icons.len(), 12);
        assert!(problems.is_empty(), "{problems:?}");
        let s = hex_rgb(&p.stroke);
        for i in &icons {
            assert_eq!(i.image.dimensions(), (MASTER, MASTER));
            // Opaque pixels are exactly the brand colours; the edges stay clear.
            for px in i.image.pixels().filter(|px| px.0[3] == 255) {
                let rgb = [px.0[0] as f32, px.0[1] as f32, px.0[2] as f32];
                let a = hex_rgb(&p.accent);
                let near = |c: [f32; 3]| (rgb[0] - c[0]).abs() + (rgb[1] - c[1]).abs() + (rgb[2] - c[2]).abs() < 4.0;
                assert!(near(s) || near(a), "{} has {:?}", i.name, px);
            }
            assert_eq!(i.image.get_pixel(0, 0).0[3], 0);
        }
        // Traced, sprite and download.
        let traced: Vec<(String, String, String)> = icons.iter().take(3).map(|i| (i.name.clone(), i.depicts.clone(), trace(i, &p).unwrap())).collect();
        assert!(traced[0].2.contains("currentColor") && traced[0].2.contains("--icon-accent"), "{}", &traced[0].2[..200.min(traced[0].2.len())]);
        assert!(!traced[0].2.contains("var(--icon-accent, var("), "accent wrapped twice");
        // Rendered PNGs carry the real accent colour (renderers don't resolve CSS variables).
        let png48 = image::load_from_memory(&icon_png(&sprite(&traced, &p), &traced[0].2, 96, None).unwrap()).unwrap().to_rgba8();
        let a = hex_rgb(&p.accent);
        assert!(png48.pixels().any(|px| px.0[3] == 255 && dist([px.0[0] as f32, px.0[1] as f32, px.0[2] as f32], a) < 10.0), "accent missing from the PNG");
        let sp = sprite(&traced, &p);
        assert_eq!(symbols(&sp).len(), 3);
        assert_eq!(symbols(&sp)[0].1, "a house");
        let files = download_files(&sp, "Icons").unwrap();
        assert!(files.iter().any(|(n, _)| n == "png/48/home.png") && files.iter().any(|(n, _)| n == "svg/phone.svg"));
        let z = zip(&files);
        assert_eq!(&z[..4], b"PK\x03\x04");
        // Set JUGG_ICON_ZIP=path to inspect the archive with other tools.
        if let Ok(path) = std::env::var("JUGG_ICON_ZIP") {
            std::fs::write(path, &z).unwrap();
        }
        assert!(contact_sheet(&sp, "#faf8f4", "#1b1a17", "#ffffff").unwrap().len() > 1000);
    }

    #[test]
    fn flags_an_icon_that_runs_into_its_neighbour() {
        let p = twelve(&brand());
        let (_, problems) = cut(&sheet(&p, true), &p).unwrap();
        assert!(problems.iter().any(|m| m.contains("calendar") && m.contains("edge")), "{problems:?}");
    }

    #[test]
    fn zip_checksums_match() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let z = zip(&[("a.txt".into(), b"hi".to_vec())]);
        assert_eq!(&z[z.len() - 22..z.len() - 18], &0x0605_4b50u32.to_le_bytes());
    }
}

// ------------------------------------------------------------------ editing a set (server)

/// A set's sprite text and row: (sprite, title, status).
async fn load_set(st: &crate::server::AppState, id: &str) -> Result<(String, String, String), String> {
    let row: Option<(String, String, String)> = jugg_db::sqlx::query_as("SELECT storage_path, title, status FROM assets WHERE id = ? AND kind = 'icon_set' AND discarded_at IS NULL")
        .bind(id)
        .fetch_optional(&st.pool)
        .await
        .map_err(|e| e.to_string())?;
    let (stored, title, status) = row.ok_or("That icon set is no longer in Assets.")?;
    if stored.contains('/') || stored.contains("..") {
        return Err("That icon set can't be read.".into());
    }
    let sprite = std::fs::read_to_string(st.cfg.assets_dir().join(&stored)).map_err(|e| e.to_string())?;
    Ok((sprite, title, status))
}

/// Every icon in a set: (name, what it shows, standalone SVG in the brand colours).
pub async fn icons(st: &crate::server::AppState, id: &str) -> Result<Vec<(String, String, String)>, String> {
    let (sprite, ..) = load_set(st, id).await?;
    Ok(symbols(&sprite).into_iter().map(|(name, title, inner)| {
        let t = unescape(&title);
        let svg = standalone(&sprite, &inner, &t);
        (name, t, svg)
    }).collect())
}

/// The set without some icons: a new version (same name, same approval: it's a
/// subset of what was approved), and the old one leaves Assets (undoable there).
pub async fn remove(st: &crate::server::AppState, user: &str, id: &str, names: &[String]) -> Result<String, String> {
    let (sprite, title, status) = load_set(st, id).await?;
    let brand = st.brand.read().await.clone();
    let p = plan_of(&sprite, &brand);
    let next = without(&sprite, names, &p).ok_or("That would leave the set empty. Discard the set instead.")?;
    let surface = brand.color("surface").unwrap_or("#faf8f4").to_string();
    let ink = brand.color("ink").unwrap_or("#1b1a17").to_string();
    let n2 = next.clone();
    let preview = tokio::task::spawn_blocking(move || contact_sheet(&n2, &surface, &ink, &surface)).await.map_err(|e| e.to_string())??;
    let new_id = crate::studio::store(&st.site, next.as_bytes(), "svg", jugg_core::AssetKind::IconSet, &title, Some(&preview), if status == "final" { "final" } else { "review" }).await?;
    if status == "final" {
        // A subset of an approved set stays approved.
        let _ = jugg_db::sqlx::query("UPDATE assets SET status = 'final', decided_at = COALESCE(decided_at, ?) WHERE id = ?").bind(jugg_core::now_unix()).bind(&new_id).execute(&st.pool).await;
    }
    let _ = jugg_db::sqlx::query("UPDATE assets SET discarded_at = ? WHERE id = ?").bind(jugg_core::now_unix()).bind(id).execute(&st.pool).await;
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "icon_set.icons_removed", &serde_json::json!({ "from": id, "to": new_id, "removed": names.len() })).await;
    Ok(new_id)
}

/// Draw more icons for a set, in its own style and colours, on the same sheet
/// geometry; when they come back they're merged into the set.
pub async fn add(st: &crate::server::AppState, user: &str, id: &str, text: &str) -> Result<String, String> {
    let (sprite, title, _) = load_set(st, id).await?;
    let existing = symbols(&sprite).len();
    let icons = parse_icons(text);
    if icons.is_empty() {
        return Err("Name the icons to add, one per line: “phone: a phone handset”.".into());
    }
    if icons.len() > MAX_PER_SHEET {
        return Err(format!("Up to {MAX_PER_SHEET} at a time."));
    }
    let brand = st.brand.read().await.clone();
    let style = plan_of(&sprite, &brand);
    let mut p = plan(&brand, icons);
    p.style = style.style;
    p.stroke = style.stroke;
    p.accent = style.accent;
    p.extends = Some(id.to_string());
    let prompt = sheet_prompt(&brand, &p);
    let conversation = format!("icons-{id}");
    let hid = crate::images::create_handoff(&st.site, &conversation, &prompt, "icon_sheet", &p.shape, &title).await?;
    jugg_db::sqlx::query("UPDATE image_handoffs SET plan_json = ? WHERE id = ?").bind(serde_json::to_string(&p).unwrap_or_default()).bind(&hid).execute(&st.pool).await.map_err(|e| e.to_string())?;
    let auto = crate::images::start_auto(st, &hid).await.unwrap_or(false);
    let _ = jugg_db::audit::append(&st.pool, Some(&st.signer), user, "icon_set.icons_requested", &serde_json::json!({ "set": id, "count": p.icons.len() })).await;
    Ok(if auto {
        format!("Drawing {} more in the set's style (a minute or two). They join the {existing} you have, and the grown set comes back to Assets for a look.", p.icons.len())
    } else {
        "The drawing request is in Assets: GPT Image isn't connected to draw it by itself, so use Open in ChatGPT there and drop the sheet back.".into()
    })
}

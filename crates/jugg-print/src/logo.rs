//! Logo concepts generated as vectors straight from the brand: no image model
//! needed, always on-palette, and outlined (text → paths) so the files render
//! identically everywhere without fonts.

use crate::{esc, png_from_svg, tree, PrintError, Result};
use jugg_brand::BrandStandards;
use serde::{Deserialize, Serialize};
use svg2pdf::usvg;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Concept {
    Monogram,
    Wordmark,
    Badge,
    Initials,
}

impl Concept {
    pub const ALL: [Concept; 4] = [Concept::Monogram, Concept::Wordmark, Concept::Badge, Concept::Initials];
    /// "monogram" / "Wordmark" / … → concept.
    pub fn parse(s: &str) -> Option<Concept> {
        Concept::ALL.into_iter().find(|c| c.label().eq_ignore_ascii_case(s.trim()))
    }
    pub fn label(self) -> &'static str {
        match self {
            Concept::Monogram => "Monogram",
            Concept::Wordmark => "Wordmark",
            Concept::Badge => "Badge",
            Concept::Initials => "Initials",
        }
    }
}

/// Colour roles; variants just swap the palette.
#[derive(Clone)]
struct Pal {
    mark: String,
    on_mark: String,
    text: String,
    sub: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Variant {
    /// Full colour, for light backgrounds.
    Primary,
    /// For dark backgrounds.
    Reversed,
    /// One colour (ink), for stamps, embossing, faxes, single-colour print.
    Mono,
    /// The mark alone, square: app icons, avatars, favicons.
    Icon,
}

impl Variant {
    pub const ALL: [Variant; 4] = [Variant::Primary, Variant::Reversed, Variant::Mono, Variant::Icon];
    pub fn label(self) -> &'static str {
        match self {
            Variant::Primary => "Primary",
            Variant::Reversed => "Reversed (dark backgrounds)",
            Variant::Mono => "One colour",
            Variant::Icon => "Icon",
        }
    }
}

fn palette(b: &BrandStandards, v: Variant) -> Pal {
    let c = |s: &str, f: &str| b.color(s).unwrap_or(f).to_string();
    let (ink, surface, primary, pink, soft) = (c("ink", "#1b1a17"), c("surface", "#faf8f4"), c("primary", "#c2502a"), c("primary-ink", "#ffffff"), c("ink-soft", "#5e5a52"));
    match v {
        Variant::Primary | Variant::Icon => Pal { mark: primary, on_mark: pink, text: ink, sub: soft },
        Variant::Reversed => Pal { mark: primary, on_mark: pink, text: surface.clone(), sub: surface },
        Variant::Mono => Pal { mark: ink.clone(), on_mark: surface, text: ink.clone(), sub: ink },
    }
}

pub fn initials(name: &str, max: usize) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| w.chars().next().is_some_and(|c| c.is_alphanumeric())).collect();
    let s: String = words.iter().take(max).filter_map(|w| w.chars().next()).flat_map(|c| c.to_uppercase()).collect();
    if s.is_empty() {
        "•".into()
    } else {
        s
    }
}

/// The mark part of a concept, centred on (cx, cy), `size` across.
fn mark(concept: Concept, b: &BrandStandards, p: &Pal, cx: f32, cy: f32, size: f32) -> String {
    let font = esc(&b.typography.heading.family);
    let r = size / 2.0;
    let one = esc(&initials(&b.name, 1));
    match concept {
        Concept::Monogram | Concept::Wordmark => format!(
            r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{m}"/><text x="{cx}" y="{ty}" text-anchor="middle" font-family="{font}" font-weight="700" font-size="{fs}" fill="{o}">{one}</text>"#,
            m = p.mark, o = p.on_mark, ty = cy + size * 0.19, fs = size * 0.56
        ),
        Concept::Badge => format!(
            r#"<rect x="{x}" y="{y}" width="{size}" height="{size}" rx="{rx}" fill="{m}"/><text x="{cx}" y="{ty}" text-anchor="middle" font-family="{font}" font-weight="700" font-size="{fs}" fill="{o}">{one}</text>"#,
            x = cx - r, y = cy - r, rx = size * 0.24, m = p.text, o = if p.text == p.on_mark { p.mark.clone() } else { p.sub.replace(&p.sub, &p.on_mark) }, ty = cy + size * 0.19, fs = size * 0.56
        ),
        Concept::Initials => {
            let two = esc(&initials(&b.name, 2));
            let d = r * 0.98;
            format!(
                r#"<rect x="{x}" y="{y}" width="{w}" height="{w}" rx="{rx}" fill="{m}" transform="rotate(45 {cx} {cy})"/><text x="{cx}" y="{ty}" text-anchor="middle" font-family="{font}" font-weight="700" font-size="{fs}" letter-spacing="-1" fill="{o}">{two}</text>"#,
                x = cx - d * 0.72, y = cy - d * 0.72, w = d * 1.44, rx = size * 0.14, m = p.mark, o = p.on_mark, ty = cy + size * 0.13, fs = size * if two.chars().count() > 1 { 0.36 } else { 0.5 }
            )
        }
    }
}

/// The business name in 1–3 balanced lines (long names stack instead of
/// stretching into an unreadable single line).
pub fn name_lines(name: &str) -> Vec<String> {
    let chars = name.chars().count();
    if chars <= 22 {
        return vec![name.trim().to_string()];
    }
    let n = chars.div_ceil(22).min(3);
    let mut m = chars.div_ceil(n);
    loop {
        let lines = crate::book::balanced(name, m);
        if lines.len() <= n || m > chars {
            return lines;
        }
        m += 1;
    }
}

/// Stacked text lines (centred or left-aligned) as one SVG fragment.
fn lines_svg(lines: &[String], x: f32, y0: f32, step: f32, size: f32, anchor: &str, font: &str, fill: &str, tracking: f32, last_dot: Option<&str>) -> String {
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let dot = if i + 1 == lines.len() { last_dot.map(|m| format!(r#"<tspan fill="{m}">.</tspan>"#)).unwrap_or_default() } else { String::new() };
            format!(r#"<text x="{x}" y="{}" text-anchor="{anchor}" font-family="{font}" font-weight="700" font-size="{size}" letter-spacing="{tracking}" fill="{fill}">{}{dot}</text>"#, y0 + i as f32 * step, esc(l))
        })
        .collect()
}

/// Unpadded content for a concept/variant, laid out on a generous canvas.
fn content(concept: Concept, b: &BrandStandards, v: Variant) -> String {
    let p = palette(b, v);
    let font = esc(&b.typography.heading.family);
    let name = esc(&b.name);
    if v == Variant::Icon {
        let c = if concept == Concept::Wordmark { Concept::Badge } else { concept };
        let p = if c == Concept::Badge { Pal { text: p.mark.clone(), on_mark: p.on_mark.clone(), ..p } } else { p };
        return mark(c, b, &p, 128.0, 128.0, 200.0);
    }
    let lines = name_lines(&b.name);
    if lines.len() > 1 {
        return match concept {
            Concept::Monogram => format!("{}{}", mark(concept, b, &p, 400.0, 110.0, 140.0), lines_svg(&lines, 400.0, 262.0, 62.0, 54.0, "middle", &font, &p.text, -1.2, None)),
            Concept::Wordmark => lines_svg(&lines, 32.0, 150.0, 82.0, 72.0, "start", &font, &p.text, -2.0, Some(&p.mark)),
            Concept::Badge => {
                let p2 = Pal { text: if v == Variant::Reversed { p.mark.clone() } else { p.text.clone() }, ..p.clone() };
                format!("{}{}", mark(concept, b, &p2, 400.0, 150.0, 140.0), lines_svg(&lines, 400.0, 292.0, 52.0, 44.0, "middle", &font, &p.text, -0.8, None))
            }
            Concept::Initials => {
                let top = 120.0 - (lines.len() as f32 - 1.0) * 56.0 / 2.0 + 18.0;
                format!("{}{}", mark(concept, b, &p, 100.0, 120.0, 128.0), lines_svg(&lines, 196.0, top, 56.0, 50.0, "start", &font, &p.text, -1.0, None))
            }
        };
    }
    match concept {
        Concept::Monogram => format!(
            r#"{m}<text x="168" y="138" font-family="{font}" font-weight="700" font-size="54" letter-spacing="-1.2" fill="{t}">{name}</text>"#,
            m = mark(concept, b, &p, 88.0, 120.0, 112.0), t = p.text
        ),
        Concept::Wordmark => format!(
            r#"<text x="32" y="150" font-family="{font}" font-weight="700" font-size="72" letter-spacing="-2" fill="{t}">{name}<tspan fill="{m}">.</tspan></text>"#,
            t = p.text, m = p.mark
        ),
        Concept::Badge => {
            let p2 = Pal { text: if v == Variant::Reversed { p.mark.clone() } else { p.text.clone() }, ..p.clone() };
            format!(
                r#"{m}<text x="400" y="292" text-anchor="middle" font-family="{font}" font-weight="700" font-size="44" letter-spacing="-0.8" fill="{t}">{name}</text>"#,
                m = mark(concept, b, &p2, 400.0, 150.0, 140.0), t = p.text
            )
        }
        Concept::Initials => {
            // Tagline only if it fits whole (at a word boundary); never cut mid-word.
            let tag = b.tagline.as_deref().and_then(|t| {
                let mut out = String::new();
                for w in t.split_whitespace() {
                    if out.chars().count() + w.chars().count() + 1 > 42 {
                        return (out.chars().count() >= 18).then_some(out);
                    }
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(w);
                }
                Some(out)
            }).map(|t| {
                format!(r#"<text x="196" y="168" font-family="{body}" font-weight="500" font-size="20" fill="{s}">{t}</text>"#, body = esc(&b.typography.body.family), s = p.sub, t = esc(&t))
            });
            format!(
                r#"{m}<text x="196" y="{ny}" font-family="{font}" font-weight="700" font-size="50" letter-spacing="-1" fill="{t}">{name}</text>{tag}"#,
                m = mark(concept, b, &p, 100.0, 120.0, 128.0), t = p.text, ny = if tag.is_some() { 128 } else { 138 }, tag = tag.unwrap_or_default()
            )
        }
    }
}

fn wrap(content: &str, vb: (f32, f32, f32, f32)) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}">{content}</svg>"#, x = vb.0, y = vb.1, w = vb.2, h = vb.3)
}

/// Text → paths, tight viewBox with padding. The result needs no fonts.
fn outline(content: &str, pad: f32, square: bool) -> Result<String> {
    let probe = tree(&wrap(content, (0.0, 0.0, 2400.0, 800.0)))?;
    let bb = probe.root().abs_stroke_bounding_box();
    let (mut x, mut y, mut w, mut h) = (bb.x() - pad, bb.y() - pad, bb.width() + 2.0 * pad, bb.height() + 2.0 * pad);
    if square {
        let s = w.max(h);
        x -= (s - w) / 2.0;
        y -= (s - h) / 2.0;
        w = s;
        h = s;
    }
    let t = tree(&wrap(content, (x, y, w, h)))?;
    Ok(t.to_string(&usvg::WriteOptions::default()))
}

#[derive(Debug, Clone)]
pub struct LogoFile {
    pub concept: Concept,
    pub variant: Variant,
    pub svg: String,
    pub png: Vec<u8>,
}

pub fn logo(b: &BrandStandards, concept: Concept, variant: Variant) -> Result<LogoFile> {
    let mut svg = outline(&content(concept, b, variant), if variant == Variant::Icon { 16.0 } else { 24.0 }, variant == Variant::Icon)?;
    if variant == Variant::Reversed {
        // Every part of the mark must hold 3:1 against the dark ground.
        svg = on_ground(b, &svg, &tok(b, "ink"));
    }
    // Reversed and light-mono previews sit on ink so they're visible in the library.
    let preview_svg = if variant == Variant::Reversed {
        let bg = b.color("ink").unwrap_or("#1b1a17");
        svg.replacen('>', &format!("><rect x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\" fill=\"{bg}\"/>"), 1)
    } else {
        svg.clone()
    };
    let scale = if variant == Variant::Icon { 2.0 } else { 1.5 };
    let png = png_from_svg(&preview_svg, scale).map_err(|e| PrintError::Render(e.to_string()))?;
    Ok(LogoFile { concept, variant, svg, png })
}

/// Four concepts in primary colours, for the owner to choose from.
pub fn concepts(b: &BrandStandards) -> Result<Vec<LogoFile>> {
    Concept::ALL.iter().map(|c| logo(b, *c, Variant::Primary)).collect()
}

/// The full set for the chosen concept.
pub fn variants(b: &BrandStandards, concept: Concept) -> Result<Vec<LogoFile>> {
    Variant::ALL.iter().map(|v| logo(b, concept, *v)).collect()
}

// ---------------------------------------------------------------- the logo kit

/// The one set of logo files every tool uses: brand book, social posts,
/// business cards, email signature, website header and favicon.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LogoKit {
    /// Full colour, for light grounds.
    pub primary: String,
    /// For dark grounds (every part ≥ 3:1 against ink).
    pub reversed: String,
    /// One colour (ink), with knockouts in surface.
    pub mono: String,
    /// The mark alone, square.
    pub icon: String,
}

impl LogoKit {
    /// A generated concept's kit.
    pub fn from_concept(b: &BrandStandards, concept: Concept) -> Result<LogoKit> {
        Ok(LogoKit {
            primary: logo(b, concept, Variant::Primary)?.svg,
            reversed: logo(b, concept, Variant::Reversed)?.svg,
            mono: logo(b, concept, Variant::Mono)?.svg,
            icon: logo(b, concept, Variant::Icon)?.svg,
        })
    }

    /// The brand's generated kit: its adopted concept, else the monogram.
    pub fn generated(b: &BrandStandards) -> Result<LogoKit> {
        Self::from_concept(b, b.logo.concept.as_deref().and_then(Concept::parse).unwrap_or(Concept::Monogram))
    }

    /// A finished lockup (e.g. a traced logo): snap near-palette fills to the
    /// exact tokens and derive the reversed, one-colour and icon versions. The
    /// icon is the mark alone when it can be isolated from the lettering,
    /// otherwise the brand monogram.
    pub fn from_lockup(b: &BrandStandards, svg: &str) -> Result<LogoKit> {
        let primary = snap_to_palette(b, svg);
        tree(&primary)?;
        let reversed = on_ground(b, &primary, &tok(b, "ink"));
        let mono = one_colour(b, &primary);
        let icon = match extract_icon(&primary) {
            Some(i) => i,
            None => logo(b, Concept::Monogram, Variant::Icon)?.svg,
        };
        Ok(LogoKit { primary, reversed, mono, icon })
    }

    /// The lockup to place on `ground` (a `#rrggbb`), recoloured if any part
    /// would fall under 3:1 there.
    pub fn lockup_on(&self, b: &BrandStandards, ground: &str) -> String {
        let base = if is_dark(b, ground) { &self.reversed } else { &self.primary };
        on_ground(b, base, ground)
    }

    /// The icon for `ground`.
    pub fn icon_on(&self, b: &BrandStandards, ground: &str) -> String {
        on_ground(b, &self.icon, ground)
    }
}

/// PNG preview of a logo (longest side `max_px`), on `ground` when given so
/// reversed versions are visible in the asset library.
pub fn preview(svg: &str, ground: Option<&str>, max_px: u32) -> Result<Vec<u8>> {
    let open = svg.find("<svg").and_then(|s| svg[s..].find('>').map(|e| s + e + 1));
    let svg = match (ground, open) {
        (Some(bg), Some(at)) => format!("{}<rect x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\" fill=\"{}\"/>{}", &svg[..at], esc(bg), &svg[at..]),
        _ => svg.to_string(),
    };
    crate::png_fit(&svg, max_px)
}

/// Width ÷ height of an SVG (1.0 if it can't be read).
pub fn aspect(svg: &str) -> f32 {
    tree(svg).ok().map(|t| t.size().width() / t.size().height().max(0.001)).filter(|a| a.is_finite() && *a > 0.0).unwrap_or(1.0)
}

pub(crate) fn tok(b: &BrandStandards, slug: &str) -> String {
    let fallback = match slug {
        "ink" => "#1b1a17",
        "surface" => "#faf8f4",
        "primary" => "#c2502a",
        "primary-ink" => "#ffffff",
        _ => "#5e5a52",
    };
    b.color(slug).unwrap_or(fallback).to_ascii_lowercase()
}

fn contrast(a: &str, b: &str) -> f64 {
    jugg_brand::contrast_ratio(a, b).unwrap_or(1.0)
}

/// Light text reads better than dark text on this ground.
pub(crate) fn is_dark(b: &BrandStandards, ground: &str) -> bool {
    contrast(&tok(b, "surface"), ground) > contrast(&tok(b, "ink"), ground)
}

/// The palette colour (surface or ink) with the most contrast on `ground`.
pub(crate) fn best_on(b: &BrandStandards, ground: &str) -> String {
    let (s, i) = (tok(b, "surface"), tok(b, "ink"));
    if contrast(&s, ground) >= contrast(&i, ground) {
        s
    } else {
        i
    }
}

fn rgb(hex: &str) -> (f32, f32, f32) {
    let h = hex.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32;
    (p(0), p(2), p(4))
}

/// Rewrite every colour in fill/stroke/stop-color attributes and styles.
fn map_colours(svg: &str, f: impl Fn(&str) -> Option<String>) -> String {
    const KEYS: [&str; 6] = ["fill=\"", "stroke=\"", "stop-color=\"", "fill:", "stroke:", "stop-color:"];
    let bytes = svg.as_bytes();
    let mut out = String::with_capacity(svg.len());
    let mut i = 0;
    let mut copied = 0;
    while i < bytes.len() {
        let Some(key) = KEYS.iter().find(|k| svg[i..].starts_with(**k)) else {
            i += 1;
            continue;
        };
        let mut j = i + key.len();
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'#' {
            let n = bytes[j + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
            if n == 6 || n == 3 {
                let raw = &svg[j + 1..j + 1 + n];
                let hex = if n == 3 { raw.chars().flat_map(|c| [c, c]).collect::<String>() } else { raw.to_string() };
                let hex = format!("#{}", hex.to_ascii_lowercase());
                out.push_str(&svg[copied..j]);
                out.push_str(&f(&hex).unwrap_or(hex));
                copied = j + 1 + n;
                i = copied;
                continue;
            }
        }
        i = j.max(i + 1);
    }
    out.push_str(&svg[copied..]);
    out
}

/// Colours within a small distance of a palette token become that token
/// exactly (tracing drifts #2b4acb to #254acb).
pub fn snap_to_palette(b: &BrandStandards, svg: &str) -> String {
    let pal: Vec<String> = b.colors.iter().map(|c| c.hex.to_ascii_lowercase()).collect();
    map_colours(svg, |hex| {
        let (r, g, bl) = rgb(hex);
        pal.iter()
            .map(|p| {
                let (pr, pg, pb) = rgb(p);
                (((r - pr).powi(2) + (g - pg).powi(2) + (bl - pb).powi(2)).sqrt(), p)
            })
            .filter(|(d, _)| *d <= 40.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, p)| p.clone())
    })
}

/// A filled shape of a normalized SVG.
struct Shape {
    range: (usize, usize),
    fill: Option<String>,
    bbox: BBox,
    /// Bounds of each subpath (traced logos put every letter, or the whole
    /// mark, in one compound path).
    pieces: Vec<BBox>,
}

type Leaf = (Option<String>, BBox, Vec<BBox>);

/// Bounds of each closed subpath of a path, in absolute coordinates.
fn subpath_boxes(p: &usvg::Path) -> Vec<BBox> {
    use usvg::tiny_skia_path::PathSegment;
    let t = p.abs_transform();
    let mut out = Vec::new();
    let mut pts: Vec<usvg::tiny_skia_path::Point> = Vec::new();
    let flush = |pts: &mut Vec<usvg::tiny_skia_path::Point>, out: &mut Vec<BBox>| {
        if pts.len() > 1 {
            t.map_points(pts);
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in pts.iter() {
                x0 = x0.min(q.x);
                y0 = y0.min(q.y);
                x1 = x1.max(q.x);
                y1 = y1.max(q.y);
            }
            out.push((x0, y0, x1 - x0, y1 - y0));
        }
        pts.clear();
    };
    for seg in p.data().segments() {
        match seg {
            PathSegment::MoveTo(a) => {
                flush(&mut pts, &mut out);
                pts.push(a);
            }
            PathSegment::LineTo(a) => pts.push(a),
            PathSegment::QuadTo(a, b) => pts.extend([a, b]),
            PathSegment::CubicTo(a, b, c) => pts.extend([a, b, c]),
            PathSegment::Close => {}
        }
    }
    flush(&mut pts, &mut out);
    out
}

fn collect(g: &usvg::Group, out: &mut Vec<Leaf>) {
    for n in g.children() {
        match n {
            usvg::Node::Group(g) => collect(g, out),
            usvg::Node::Path(p) => {
                let fill = p.fill().and_then(|f| match f.paint() {
                    usvg::Paint::Color(c) => Some(format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)),
                    _ => None,
                });
                let r = p.abs_bounding_box();
                out.push((fill, (r.x(), r.y(), r.width(), r.height()), subpath_boxes(p)));
            }
            usvg::Node::Text(t) => collect(t.flattened(), out),
            usvg::Node::Image(_) => {}
        }
    }
}

/// Normalize (text outlined, one `<path/>` per shape) and list the shapes in
/// paint order. None when elements and shapes can't be matched one to one.
fn shapes(svg: &str) -> Option<(String, Vec<Shape>)> {
    let norm = tree(svg).ok()?.to_string(&usvg::WriteOptions::default());
    let t = tree(&norm).ok()?;
    let mut leaves = Vec::new();
    collect(t.root(), &mut leaves);
    let mut k = norm.find("</defs>").map(|i| i + 7).unwrap_or(0);
    let mut ranges = Vec::new();
    while let Some(p) = norm[k..].find("<path") {
        let s = k + p;
        let e = s + norm[s..].find("/>")? + 2;
        ranges.push((s, e));
        k = e;
    }
    if ranges.len() != leaves.len() {
        return None;
    }
    Some((norm, ranges.into_iter().zip(leaves).map(|(range, (fill, bbox, pieces))| Shape { range, fill, bbox, pieces }).collect()))
}

/// Recolour per colour class: `base` maps each original colour, then any class
/// mostly drawn on top of a shape it would now disappear into (a letter inside
/// a badge) becomes `ground` (a knockout), or the best palette colour.
fn recolour(b: &BrandStandards, svg: &str, ground: &str, base: impl Fn(&str) -> String) -> String {
    let Some((norm, shapes)) = shapes(svg) else {
        return map_colours(svg, |h| Some(base(h)));
    };
    let mut order: Vec<String> = Vec::new();
    for s in &shapes {
        if let Some(f) = &s.fill {
            if !order.contains(f) {
                order.push(f.clone());
            }
        }
    }
    let mut map: std::collections::HashMap<String, String> = order.iter().map(|c| (c.clone(), base(c))).collect();
    for c in &order {
        let mine: Vec<usize> = (0..shapes.len()).filter(|i| shapes[*i].fill.as_ref() == Some(c)).collect();
        let mut clashes: Vec<String> = Vec::new();
        for &i in &mine {
            let (x, y, w, h) = shapes[i].bbox;
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            let under = (0..i).rev().find(|&j| {
                let s = &shapes[j];
                let (jx, jy, jw, jh) = s.bbox;
                s.fill.is_some() && s.fill.as_ref() != Some(c) && cx >= jx && cx <= jx + jw && cy >= jy && cy <= jy + jh && jw * jh > w * h * 1.2
            });
            if let Some(local) = under.and_then(|j| shapes[j].fill.as_ref()).and_then(|f| map.get(f)) {
                if contrast(&map[c], local) < 3.0 {
                    clashes.push(local.clone());
                }
            }
        }
        if !mine.is_empty() && clashes.len() * 2 > mine.len() {
            let local = &clashes[0];
            let pick = if contrast(ground, local) >= 3.0 { ground.to_string() } else { best_on(b, local) };
            map.insert(c.clone(), pick);
        }
    }
    map_colours(&norm, |h| map.get(h).cloned().or_else(|| Some(base(h))))
}

/// The logo recoloured so every colour holds ≥ 3:1 against `ground`: colours
/// that fail become the palette's best colour on that ground (white-on-dark),
/// knockouts become the ground. Colours that already pass are kept.
pub fn on_ground(b: &BrandStandards, svg: &str, ground: &str) -> String {
    let ground = ground.to_ascii_lowercase();
    let repl = best_on(b, &ground);
    recolour(b, svg, &ground, |c| if contrast(c, &ground) >= 3.0 { c.to_string() } else { repl.clone() })
}

/// One colour: everything ink, knockouts paper (surface).
pub fn one_colour(b: &BrandStandards, svg: &str) -> String {
    let ink = tok(b, "ink");
    recolour(b, svg, &tok(b, "surface"), |_| ink.clone())
}

/// Lowest contrast between `ground` and any colour of the logo that sits
/// directly on it (knockouts inside other shapes don't count).
pub fn ground_contrast(svg: &str, ground: &str) -> f64 {
    let Some((_, shapes)) = shapes(svg) else { return 1.0 };
    let mut worst = 21.0f64;
    for (i, s) in shapes.iter().enumerate() {
        let Some(f) = &s.fill else { continue };
        let (x, y, w, h) = s.bbox;
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let on_other = (0..i).any(|j| {
            let o = &shapes[j];
            let (jx, jy, jw, jh) = o.bbox;
            o.fill.is_some() && o.fill.as_ref() != Some(f) && cx >= jx && cx <= jx + jw && cy >= jy && cy <= jy + jh && jw * jh > w * h * 1.2
        });
        if !on_other {
            worst = worst.min(contrast(f, ground));
        }
    }
    worst
}

type BBox = (f32, f32, f32, f32);


/// One subpath of one shape.
struct Piece {
    shape: usize,
    bbox: BBox,
}

fn union(pieces: &[Piece], idx: &[usize]) -> BBox {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &i in idx {
        let (x, y, w, h) = pieces[i].bbox;
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x + w);
        y1 = y1.max(y + h);
    }
    (x0, y0, x1 - x0, y1 - y0)
}

/// Pieces grouped into bands of clear space along one axis (true = rows by y).
fn bands(pieces: &[Piece], rows: bool) -> Vec<Vec<usize>> {
    let span = |i: usize| {
        let (x, y, w, h) = pieces[i].bbox;
        if rows {
            (y, y + h)
        } else {
            (x, x + w)
        }
    };
    let all: Vec<usize> = (0..pieces.len()).collect();
    let total = union(pieces, &all);
    let tol = if rows { total.3 } else { total.2 } * 0.01;
    let mut idx = all;
    idx.sort_by(|a, b| span(*a).0.total_cmp(&span(*b).0));
    let mut out: Vec<(f32, Vec<usize>)> = Vec::new();
    for i in idx {
        let (s, e) = span(i);
        match out.last_mut() {
            Some((end, members)) if s <= *end + tol => {
                *end = end.max(e);
                members.push(i);
            }
            _ => out.push((e, vec![i])),
        }
    }
    out.into_iter().map(|(_, m)| m).collect()
}

fn ratio(b: BBox) -> f32 {
    b.2 / b.3.max(0.001)
}

/// A row of lettering: wide and made of several pieces.
fn text_like(pieces: &[Piece], idx: &[usize]) -> bool {
    idx.len() >= 3 && ratio(union(pieces, idx)) > 3.0
}

/// The mark alone, cut from a lockup: a group separated from the lettering by
/// clear space (above/below or beside it). Works on subpaths, so a traced logo
/// whose letters share one compound path still separates. None if it can't be
/// isolated cleanly.
pub fn extract_icon(svg: &str) -> Option<String> {
    let (norm, shapes) = shapes(svg)?;
    let pieces: Vec<Piece> = shapes.iter().enumerate().flat_map(|(i, s)| s.pieces.iter().map(move |b| Piece { shape: i, bbox: *b })).filter(|p| p.bbox.2 > 0.0 || p.bbox.3 > 0.0).collect();
    if pieces.is_empty() {
        return None;
    }
    let near_square = |b: BBox| (0.4..=2.5).contains(&ratio(b));
    let mut pick: Option<Vec<usize>> = None;
    // Stacked: mark above (or below) the lettering rows.
    let rows = bands(&pieces, true);
    if rows.len() >= 2 {
        let ok = |a: &[Vec<usize>], rest: &[Vec<usize>]| {
            let flat: Vec<usize> = a.concat();
            (!a.iter().any(|r| text_like(&pieces, r)) && rest.iter().any(|r| text_like(&pieces, r)) && near_square(union(&pieces, &flat))).then_some(flat)
        };
        // The mark is every non-lettering row up to the first lettering row
        // (a mark often has detached parts: an arrow above a mountain).
        pick = (0..rows.len() - 1).rev().find_map(|k| ok(&rows[..=k], &rows[k + 1..])).or_else(|| (1..rows.len()).find_map(|k| ok(&rows[k..], &rows[..k])));
    }
    // Side by side: mark left (or right) of the lettering, taller or in its own colour.
    if pick.is_none() {
        let cols = bands(&pieces, false);
        if cols.len() >= 2 {
            let colours = |idx: &[usize]| idx.iter().filter_map(|i| shapes[pieces[*i].shape].fill.clone()).collect::<std::collections::HashSet<_>>();
            let ok = |a: &[Vec<usize>], rest: &[Vec<usize>]| {
                let (fa, fr): (Vec<usize>, Vec<usize>) = (a.concat(), rest.concat());
                let (ua, ur) = (union(&pieces, &fa), union(&pieces, &fr));
                (near_square(ua) && fr.len() >= 3 && ratio(ur) > 2.0 && (ua.3 >= ur.3 * 1.25 || colours(&fa).is_disjoint(&colours(&fr)))).then_some(fa)
            };
            pick = (0..cols.len() - 1).find_map(|k| ok(&cols[..=k], &cols[k + 1..])).or_else(|| (1..cols.len()).rev().find_map(|k| ok(&cols[k..], &cols[..k])));
        }
    }
    // A compact logo (a badge) is its own icon.
    let all: Vec<usize> = (0..pieces.len()).collect();
    if pick.is_none() && (0.7..=1.4).contains(&ratio(union(&pieces, &all))) {
        pick = Some(all);
    }
    let picked = pick?;
    // Whole elements only: a path with pieces on both sides can't be cut cleanly.
    let mut keep = Vec::new();
    for i in 0..shapes.len() {
        let mine: Vec<usize> = (0..pieces.len()).filter(|p| pieces[*p].shape == i).collect();
        let inside = mine.iter().filter(|p| picked.contains(p)).count();
        if inside == mine.len() && inside > 0 {
            keep.push(i);
        } else if inside > 0 {
            return None;
        }
    }
    let (x, y, w, h) = union(&pieces, &picked);
    let side = w.max(h) * 1.16;
    let (vx, vy) = (x + w / 2.0 - side / 2.0, y + h / 2.0 - side / 2.0);
    let open_end = norm.find("<svg").and_then(|s| norm[s..].find('>').map(|e| s + e + 1))?;
    let close = norm.rfind("</svg>")?;
    let mut inner = String::new();
    let mut at = open_end;
    for (i, s) in shapes.iter().enumerate() {
        inner.push_str(&norm[at..s.range.0]);
        if keep.contains(&i) {
            inner.push_str(&norm[s.range.0..s.range.1]);
        }
        at = s.range.1;
    }
    inner.push_str(&norm[at..close]);
    let n = |v: f32| format!("{v:.2}");
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{s}" height="{s}" viewBox="{} {} {s} {s}">{inner}</svg>"#,
        n(vx),
        n(vy),
        s = n(side)
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A traced-style stacked lockup: a two-part mark in (drifted) primary
    /// above two rows of lettering in (drifted) ink.
    pub(crate) fn traced_lockup() -> String {
        let mut s = String::from(r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="560" viewBox="0 0 800 560">"##);
        s.push_str(r##"<path fill="#254acb" d="M150 350 L400 60 L650 350 Z"/><path fill="#254acb" d="M380 40 L460 40 L420 0 Z"/>"##);
        for i in 0..9 {
            let x = 40.0 + i as f32 * 80.0;
            s.push_str(&format!(r##"<path fill="#1e1a17" d="M{x} 390 h60 v70 h-60 Z"/>"##));
        }
        for i in 0..11 {
            let x = 110.0 + i as f32 * 54.0;
            s.push_str(&format!(r##"<path fill="#1e1a17" d="M{x} 490 h36 v36 h-36 Z"/>"##));
        }
        s.push_str("</svg>");
        s
    }

    #[test]
    fn kit_from_a_traced_lockup() {
        let mut b = BrandStandards::default();
        b.name = "Northwind Climbing Co".into();
        if let Some(c) = b.colors.iter_mut().find(|c| c.slug == "primary") {
            c.hex = "#2b4acb".into();
        }
        let kit = LogoKit::from_lockup(&b, &traced_lockup()).unwrap();
        assert!(kit.primary.contains("#2b4acb") && !kit.primary.contains("#254acb"), "snapped to the exact primary");
        assert!(kit.primary.contains("#1b1a17"), "snapped to the exact ink");
        let ink = tok(&b, "ink");
        assert!(ground_contrast(&kit.reversed, &ink) >= 3.0, "reversed holds 3:1 on ink");
        assert!(ground_contrast(&kit.lockup_on(&b, &tok(&b, "primary")), &tok(&b, "primary")) >= 3.0, "and on the accent colour");
        // One colour: only ink.
        let mono_colours: std::collections::HashSet<String> = shapes(&kit.mono).unwrap().1.into_iter().filter_map(|s| s.fill).collect();
        assert_eq!(mono_colours.into_iter().collect::<Vec<_>>(), vec![ink.clone()]);
        // Icon: the mark alone, square, no lettering.
        let icon = shapes(&kit.icon).unwrap().1;
        assert_eq!(icon.len(), 2, "two mark shapes, no letters");
        assert!((aspect(&kit.icon) - 1.0).abs() < 0.01);
        // A plain wordmark has no separable mark: icon falls back to the monogram.
        let word = r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="100" viewBox="0 0 800 100"><path fill="#1b1a17" d="M0 0h60v90H0z"/><path fill="#1b1a17" d="M80 0h60v90H80z"/><path fill="#1b1a17" d="M160 0h60v90h-60z"/><path fill="#1b1a17" d="M240 0h60v90h-60z"/></svg>"##;
        assert!(extract_icon(word).is_none());
        // Vectorverter writes one compound path per colour: the mark is one
        // path, every letter of both rows another. Still separable.
        let mut letters = String::new();
        for i in 0..9 {
            letters.push_str(&format!("M{} 390 h60 v70 h-60 Z ", 40 + i * 80));
        }
        for i in 0..11 {
            letters.push_str(&format!("M{} 490 h36 v36 h-36 Z ", 110 + i * 54));
        }
        let compound = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="560" viewBox="0 0 800 560"><path fill="#2b4acb" d="M150 350 L400 60 L650 350 Z M380 40 L460 40 L420 0 Z"/><path fill="#1b1a17" d="{letters}"/></svg>"##);
        let icon = extract_icon(&compound).expect("mark separated from compound lettering");
        assert_eq!(shapes(&icon).unwrap().1.len(), 1);
        assert!(!icon.contains("#1b1a17"), "no lettering in the icon");
    }

    #[test]
    fn reversed_concepts_hold_contrast_and_knock_out() {
        let mut b = BrandStandards::default();
        b.name = "Northwind Climbing & Mountaineering Cooperative of Vancouver Island".into();
        if let Some(c) = b.colors.iter_mut().find(|c| c.slug == "primary") {
            c.hex = "#2b4acb".into(); // 2.4:1 on ink: must not be used on dark grounds
        }
        for c in Concept::ALL {
            let kit = LogoKit::from_concept(&b, c).unwrap();
            assert!(ground_contrast(&kit.reversed, &tok(&b, "ink")) >= 3.0, "{c:?}");
            assert!(aspect(&kit.primary) < 4.5, "{c:?}: long names stack ({})", aspect(&kit.primary));
        }
        assert_eq!(name_lines(&b.name).len(), 3);
        assert_eq!(name_lines("Harbour Bakery"), vec!["Harbour Bakery".to_string()]);
    }

    #[test]
    fn concepts_are_outlined_and_on_palette() {
        let mut b = BrandStandards::default();
        b.name = "Harbour Bakery".into();
        b.tagline = Some("Small-batch sourdough".into());
        for l in concepts(&b).unwrap() {
            assert!(!l.svg.contains("<text"), "{:?} still has live text", l.concept);
            assert!(l.svg.contains("<path"));
            let r = jugg_brand::gate::check_svg(&b, &l.svg, jugg_brand::gate::Strictness::Exact);
            assert!(r.passed, "{:?}: {:?}", l.concept, r.findings);
            assert!(l.png.starts_with(&[0x89, b'P']));
            if let Ok(dir) = std::env::var("JUGG_PRINT_DUMP") {
                std::fs::write(format!("{dir}/concept-{:?}.png", l.concept), &l.png).unwrap();
            }
        }
        let vs = variants(&b, Concept::Monogram).unwrap();
        assert_eq!(vs.len(), 4);
        let icon = &vs[3];
        let t = crate::tree(&icon.svg).unwrap();
        assert!((t.size().width() - t.size().height()).abs() < 0.5, "icon is square");
        assert_eq!(initials("harbour bakery & co", 2), "HB");
    }
}

//! Logo concepts generated as vectors straight from the brand: no image model
//! needed, always on-palette, and outlined (text → paths) so the files render
//! identically everywhere without fonts.

use crate::text::{font, ink_box};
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
    /// A simple geometric mark drawn from the business's industry words.
    Symbol,
}

impl Concept {
    pub const ALL: [Concept; 5] = [Concept::Monogram, Concept::Wordmark, Concept::Badge, Concept::Initials, Concept::Symbol];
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
            Concept::Symbol => "Symbol",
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
    /// The ground the logo sits on (knockouts are drawn in it).
    ground: String,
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
        Variant::Primary | Variant::Icon => Pal { mark: primary, on_mark: pink, text: ink, sub: soft, ground: surface },
        Variant::Reversed => Pal { mark: primary, on_mark: pink, text: surface.clone(), sub: surface, ground: ink },
        Variant::Mono => Pal { mark: ink.clone(), on_mark: surface.clone(), text: ink.clone(), sub: ink, ground: surface },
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

/// Display tracking (em) by size: big type is set tighter, as a designer would.
fn optical_track(size: f32) -> f32 {
    if size >= 60.0 {
        -0.025
    } else if size >= 36.0 {
        -0.018
    } else if size >= 20.0 {
        -0.01
    } else {
        0.0
    }
}

fn heavy(t: &jugg_brand::FontToken) -> u16 {
    t.weights.iter().max().copied().unwrap_or(700)
}

/// One line placed so its *ink* starts at `left` on `baseline`; returns the
/// element and its ink box (x0, y0, x1, y1).
#[allow(clippy::too_many_arguments)]
fn set_line(family: &str, weight: u16, size: f32, ls: f32, text: &str, left: f32, baseline: f32, fill: &str) -> (String, (f32, f32, f32, f32)) {
    let b = ink_box(family, weight, size, ls, text);
    let x = left - b.0;
    (
        format!(r#"<text x="{x:.2}" y="{baseline:.2}" font-family="{}" font-weight="{weight}" font-size="{size:.2}" letter-spacing="{ls:.3}" fill="{fill}">{}</text>"#, font(family), esc(text)),
        (left, baseline + b.1, left + b.2 - b.0, baseline + b.3),
    )
}

/// Glyphs optically centred on (cx, cy) by their measured ink, not the em box.
#[allow(clippy::too_many_arguments)]
fn centred(family: &str, weight: u16, size: f32, ls: f32, text: &str, cx: f32, cy: f32, fill: &str) -> String {
    let b = ink_box(family, weight, size, ls, text);
    let (x, y) = (cx - (b.0 + b.2) / 2.0, cy - (b.1 + b.3) / 2.0);
    format!(r#"<text x="{x:.2}" y="{y:.2}" font-family="{}" font-weight="{weight}" font-size="{size:.2}" letter-spacing="{ls:.3}" fill="{fill}">{}</text>"#, font(family), esc(text))
}

/// Font size at which `text`'s ink is `h` tall (cap height for capitals).
fn size_for_height(family: &str, weight: u16, text: &str, h: f32) -> f32 {
    let b = ink_box(family, weight, 100.0, 0.0, text);
    let ink = (b.3 - b.1).max(1.0);
    100.0 * h / ink
}

/// Words that describe the trade rather than name the business: set smaller,
/// in tracked capitals, under the distinctive part ("Northwind" / "CLIMBING CO").
const DESCRIPTORS: [&str; 52] = [
    "co", "co.", "company", "inc", "inc.", "ltd", "ltd.", "llc", "group", "studio", "studios", "bakery", "cafe", "café", "coffee", "climbing", "gym", "collective",
    "cooperative", "co-op", "design", "designs", "consulting", "services", "partners", "shop", "store", "supply", "works", "labs", "lab", "kitchen", "house", "clinic",
    "salon", "fitness", "law", "legal", "landscaping", "construction", "builders", "realty", "media", "agency", "creative", "roasters", "brewing", "dental", "wellness",
    "yoga", "photography", "&",
];

/// (distinctive part, trade descriptor) when the name splits cleanly.
pub fn split_name(name: &str) -> (String, Option<String>) {
    let words: Vec<&str> = name.split_whitespace().collect();
    let total = name.trim().chars().count();
    let at = (1..words.len()).find(|&i| DESCRIPTORS.contains(&words[i].to_lowercase().trim_matches(|c: char| c == ',' || c == '.').to_string().as_str()) || words[i] == "&");
    match at {
        Some(i) => {
            let (main, desc) = (words[..i].join(" "), words[i..].join(" "));
            if total <= 32 && main.chars().count() <= 22 && desc.chars().count() <= 24 {
                (main, Some(desc))
            } else {
                (name.trim().to_string(), None)
            }
        }
        None => (name.trim().to_string(), None),
    }
}

/// The name as a typeset block: the distinctive part in the heading face at
/// its heaviest weight with optical tracking, the descriptor in tracked
/// capitals justified to the same width. Laid out from (0, 0) = first
/// baseline, left edge of the ink. Returns (svg, width, ink top, last baseline).
fn name_block(b: &BrandStandards, size: f32, fill: &str, desc_fill: &str, centre: bool) -> (String, f32, f32, f32) {
    let hf = &b.typography.heading.family;
    let hw = heavy(&b.typography.heading);
    let ls = optical_track(size) * size;
    let (main, desc) = split_name(&b.name);
    let lines = if desc.is_some() { vec![main] } else { name_lines(&b.name) };
    let boxes: Vec<_> = lines.iter().map(|l| ink_box(hf, hw, size, ls, l)).collect();
    let mut w = boxes.iter().map(|x| x.2 - x.0).fold(0.0f32, f32::max);
    let step = size * 1.08;
    // Descriptor: tracked caps, width-matched to the name.
    let bf = &b.typography.body.family;
    let dweight = b.typography.body.weights.iter().copied().filter(|w| *w >= 500).min().unwrap_or(600).max(500);
    let d = desc.map(|d| {
        let up = d.to_uppercase();
        let n = up.chars().count().max(2) as f32;
        let natural = |ds: f32, ls: f32| {
            let x = ink_box(bf, dweight, ds, ls, &up);
            x.2 - x.0
        };
        // Size it so it spans the name at ~0.18 em tracking, within a readable
        // range, then justify with the tracking (0.08–0.32 em).
        let mut ds = size * 0.24;
        ds = (ds * w / natural(ds, 0.18 * ds).max(1.0)).clamp(size * 0.17, size * 0.3);
        let mut dls = ((w - natural(ds, 0.0)) / (n - 1.0)).clamp(0.08 * ds, 0.32 * ds);
        let width = natural(ds, dls);
        if width > w * 1.01 {
            ds = (ds * w / width).max(size * 0.15);
            dls = 0.08 * ds;
        }
        (up, ds, dls)
    });
    let dwidth = d.as_ref().map(|(up, ds, dls)| {
        let x = ink_box(bf, dweight, *ds, *dls, up);
        x.2 - x.0
    });
    if let Some(dw) = dwidth {
        w = w.max(dw);
    }
    let mut svg = String::new();
    let mut top = 0.0f32;
    for (i, (l, bx)) in lines.iter().zip(&boxes).enumerate() {
        let left = if centre { (w - (bx.2 - bx.0)) / 2.0 } else { 0.0 };
        let (t, ink) = set_line(hf, hw, size, ls, l, left, i as f32 * step, fill);
        if i == 0 {
            top = ink.1;
        }
        svg.push_str(&t);
    }
    let mut bottom = (lines.len() as f32 - 1.0) * step;
    if let (Some((up, ds, dls)), Some(dw)) = (d, dwidth) {
        let dbox = ink_box(bf, dweight, ds, dls, &up);
        let base = bottom + size * 0.24 - dbox.1;
        let left = if centre { (w - dw) / 2.0 } else { 0.0 };
        svg.push_str(&set_line(bf, dweight, ds, dls, &up, left, base, desc_fill).0);
        bottom = base;
    }
    (svg, w, top, bottom)
}

// ---------------------------------------------------------------- industry symbols

/// Simple geometric marks, drawn in a 100-unit box centred on the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Mountain,
    Wheat,
    Bean,
    House,
    Spark,
    Nodes,
    Plus,
    Leaf,
    Wave,
    /// No industry words matched: quarter-circle tiles chosen from the name.
    Abstract,
}

/// (symbol, keyword stems, scenery?) Scenery words ("harbour", "garden") only
/// win when no trade word is found ("Harbour Bakery" is a bakery).
const SYMBOL_WORDS: [(Symbol, &[&str], bool); 9] = [
    (Symbol::Wheat, &["bake", "bakery", "bread", "sourdough", "pastry", "patisserie", "flour", "cake"], false),
    (Symbol::Bean, &["coffee", "cafe", "café", "espresso", "roast", "barista"], false),
    (Symbol::Mountain, &["climb", "boulder", "mountain", "alpine", "hike", "hiking", "trek", "ski", "summit", "outdoor", "adventure"], false),
    (Symbol::House, &["build", "construct", "home", "house", "roof", "realty", "property", "renovat", "plumb", "carpent", "contractor"], false),
    (Symbol::Nodes, &["tech", "software", "digital", "data", "web", "app", "code", "cloud", "network", "computer"], false),
    (Symbol::Plus, &["health", "clinic", "care", "dental", "medical", "physio", "therapy", "pharma", "wellness"], false),
    (Symbol::Spark, &["design", "creative", "studio", "art", "photo", "film", "media", "agency"], false),
    (Symbol::Leaf, &["garden", "landscap", "plant", "flower", "florist", "farm", "organic", "leaf", "tree", "forest", "eco"], true),
    (Symbol::Wave, &["harbour", "harbor", "sea", "ocean", "marine", "boat", "sail", "surf", "fish", "wave", "coast", "beach", "lake", "river", "bay"], true),
];

/// The mark for a business, from the words in its name, then its tagline.
pub fn symbol_for(b: &BrandStandards) -> Symbol {
    let text = format!("{} {}", b.name, b.tagline.as_deref().unwrap_or_default()).to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric() && c != 'é').filter(|w| !w.is_empty()).collect();
    let hit = |w: &str, k: &str| if k.chars().count() <= 4 { w == k || w == format!("{k}s") } else { w.starts_with(k) };
    for scenery in [false, true] {
        for w in &words {
            if let Some((s, _, _)) = SYMBOL_WORDS.iter().find(|(_, ks, sc)| *sc == scenery && ks.iter().any(|k| hit(w, k))) {
                return *s;
            }
        }
    }
    Symbol::Abstract
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The symbol at (cx, cy), `size` across: main colour `a`, second colour `bb`,
/// cut details in `knock` (the colour behind it).
#[allow(clippy::too_many_arguments)]
fn symbol_svg(sym: Symbol, name: &str, cx: f32, cy: f32, size: f32, a: &str, bb: &str, knock: &str) -> String {
    let body = match sym {
        Symbol::Mountain => format!(
            r#"<path fill="{bb}" d="M-4 40 L20 -6 L48 40 Z"/><path fill="{a}" d="M-48 40 L-12 -36 L26 40 Z"/><path fill="{knock}" d="M-12 -36 L-21.7 -15.5 L-15 -20 L-9 -13 L-2.3 -15.5 Z"/>"#
        ),
        Symbol::Wheat => {
            let mut g = format!(r#"<rect fill="{a}" x="-2.5" y="-16" width="5" height="64" rx="2.5"/><ellipse fill="{a}" cx="0" cy="-34" rx="7.5" ry="15"/>"#);
            for y in [-12.0f32, 8.0, 28.0] {
                g.push_str(&format!(r#"<ellipse fill="{a}" cx="-13" cy="{y}" rx="7" ry="14" transform="rotate(-40 -13 {y})"/><ellipse fill="{a}" cx="13" cy="{y}" rx="7" ry="14" transform="rotate(40 13 {y})"/>"#));
            }
            g
        }
        Symbol::Bean => format!(
            r#"<g transform="rotate(35)"><ellipse fill="{a}" cx="0" cy="0" rx="30" ry="44"/><path fill="{knock}" d="M-1 -40 C-16 -12 14 10 -1 40 L3 40 C18 10 -12 -12 3 -40 Z"/></g>"#
        ),
        Symbol::House => format!(
            r#"<rect fill="{bb}" x="20" y="-38" width="11" height="24"/><path fill="{a}" d="M-42 46 L-42 -4 L0 -44 L42 -4 L42 46 Z"/><rect fill="{knock}" x="-9" y="16" width="18" height="30" rx="2"/>"#
        ),
        Symbol::Spark => format!(r#"<path fill="{a}" d="M0 -48 Q6 -6 48 0 Q6 6 0 48 Q-6 6 -48 0 Q-6 -6 0 -48 Z"/><circle fill="{bb}" cx="32" cy="-32" r="8"/>"#),
        Symbol::Nodes => format!(
            r#"<path fill="{bb}" d="M-30 26 L-26 20 L2 -28 L-2 -32 Z M30 26 L26 20 L-2 -28 L2 -32 Z M-28 21 H28 V29 H-28 Z"/><circle fill="{a}" cx="0" cy="-28" r="13"/><circle fill="{a}" cx="-28" cy="25" r="13"/><circle fill="{a}" cx="28" cy="25" r="13"/>"#
        ),
        Symbol::Plus => format!(r#"<rect fill="{a}" x="-15" y="-46" width="30" height="92" rx="9"/><rect fill="{a}" x="-46" y="-15" width="92" height="30" rx="9"/><circle fill="{knock}" cx="0" cy="0" r="7"/>"#),
        Symbol::Leaf => format!(
            r#"<g transform="rotate(38)"><path fill="{a}" d="M0 -48 C34 -30 34 30 0 46 C-34 30 -34 -30 0 -48 Z"/><path fill="{knock}" d="M-1.8 -34 L1.8 -34 L1.8 40 L-1.8 40 Z"/></g>"#
        ),
        Symbol::Wave => {
            let band = |y0: f32, ph: f32| {
                let pts: Vec<(f32, f32)> = (0..=24).map(|i| {
                    let x = -48.0 + i as f32 * 4.0;
                    (x, y0 + 6.5 * ((x / 48.0 * std::f32::consts::PI * 1.5) + ph).sin())
                }).collect();
                let mut d = format!("M{:.1} {:.1}", pts[0].0, pts[0].1);
                for (x, y) in &pts[1..] {
                    d.push_str(&format!(" L{x:.1} {y:.1}"));
                }
                for (x, y) in pts.iter().rev() {
                    d.push_str(&format!(" L{x:.1} {:.1}", y + 10.0));
                }
                d + " Z"
            };
            format!(r#"<circle fill="{a}" cx="0" cy="-26" r="16"/><path fill="{a}" d="{}"/><path fill="{bb}" d="{}"/>"#, band(6.0, 0.0), band(28.0, 0.9))
        }
        Symbol::Abstract => {
            // 2×2 tiles, each a quarter circle turned by the name's hash.
            let h = fnv(name);
            let mut g = String::new();
            for i in 0..4u64 {
                let (tx, ty) = (if i % 2 == 0 { -47.0f32 } else { 2.0 }, if i < 2 { -47.0f32 } else { 2.0 });
                let turn = ((h >> (i * 2)) & 3) as f32 * 90.0;
                let fill = if (h >> (8 + i)) & 1 == 0 || i == 0 { a } else { bb };
                let (cx2, cy2) = (tx + 22.5, ty + 22.5);
                g.push_str(&format!(r#"<path fill="{fill}" transform="rotate({turn} {cx2} {cy2})" d="M{tx} {ty} H{} A45 45 0 0 1 {tx} {} Z"/>"#, tx + 45.0, ty + 45.0));
            }
            g
        }
    };
    format!(r#"<g transform="translate({cx} {cy}) scale({})">{body}</g>"#, size / 100.0)
}

/// The mark part of a concept, centred on (cx, cy), `size` across. Letters
/// are centred optically on their measured ink.
fn mark(concept: Concept, b: &BrandStandards, p: &Pal, cx: f32, cy: f32, size: f32) -> String {
    let hf = &b.typography.heading.family;
    let hw = heavy(&b.typography.heading);
    let r = size / 2.0;
    let one = initials(&b.name, 1);
    match concept {
        Concept::Monogram | Concept::Wordmark => {
            let fs = size_for_height(hf, hw, &one, size * 0.46);
            format!(r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{m}"/>{t}"#, m = p.mark, t = centred(hf, hw, fs, 0.0, &one, cx, cy, &p.on_mark))
        }
        Concept::Badge => {
            let o = if p.text == p.on_mark { p.mark.clone() } else { p.on_mark.clone() };
            let fs = size_for_height(hf, hw, &one, size * 0.44);
            format!(
                r#"<rect x="{x}" y="{y}" width="{size}" height="{size}" rx="{rx}" fill="{m}"/>{t}<rect x="{bx}" y="{by}" width="{bw}" height="{bh}" rx="{bh2}" fill="{acc}"/>"#,
                x = cx - r, y = cy - r, rx = size * 0.24, m = p.text, t = centred(hf, hw, fs, 0.0, &one, cx, cy - size * 0.03, &o),
                bx = cx - size * 0.14, by = cy + size * 0.3, bw = size * 0.28, bh = size * 0.05, bh2 = size * 0.025,
                acc = if p.text == p.mark { o.clone() } else { p.mark.clone() }
            )
        }
        Concept::Initials => {
            let two = initials(&b.name, 2);
            let d = r * 0.98;
            let fs = size_for_height(hf, hw, &two, size * if two.chars().count() > 1 { 0.27 } else { 0.36 });
            format!(
                r#"<rect x="{x}" y="{y}" width="{w}" height="{w}" rx="{rx}" fill="{m}" transform="rotate(45 {cx} {cy})"/>{t}"#,
                x = cx - d * 0.72, y = cy - d * 0.72, w = d * 1.44, rx = size * 0.14, m = p.mark, t = centred(hf, hw, fs, -0.02 * fs, &two, cx, cy, &p.on_mark)
            )
        }
        Concept::Symbol => symbol_svg(symbol_for(b), &b.name, cx, cy, size, &p.mark, &p.text, &p.ground),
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

/// Unpadded content for a concept/variant (outline() frames it).
fn content(concept: Concept, b: &BrandStandards, v: Variant) -> String {
    let p = palette(b, v);
    if v == Variant::Icon {
        let c = if concept == Concept::Wordmark { Concept::Badge } else { concept };
        let p = if c == Concept::Badge { Pal { text: p.mark.clone(), on_mark: p.on_mark.clone(), ..p } } else { p };
        return mark(c, b, &p, 128.0, 128.0, 200.0);
    }
    // Origin for blocks: well inside the probe canvas.
    let (ox, oy) = (300.0f32, 300.0f32);
    let place = |svg: &str, dx: f32, dy: f32| format!(r#"<g transform="translate({dx:.2} {dy:.2})">{svg}</g>"#);
    let stacked = name_lines(&b.name).len() > 1 && split_name(&b.name).1.is_none();
    match concept {
        Concept::Wordmark => {
            let size = 96.0;
            let (svg, w, _top, _bottom) = name_block(b, size, &p.text, &p.mark, false);
            // A single word gets a full stop in the accent colour, sitting on the baseline.
            let dot = if split_name(&b.name).1.is_none() && !stacked {
                let rr = size * 0.075;
                format!(r#"<circle cx="{:.2}" cy="{:.2}" r="{rr:.2}" fill="{}"/>"#, w + size * 0.06 + rr, -rr, p.mark)
            } else {
                String::new()
            };
            place(&format!("{svg}{dot}"), ox, oy)
        }
        Concept::Monogram | Concept::Initials if !stacked => {
            let size = if concept == Concept::Monogram { 60.0 } else { 54.0 };
            let (svg, _w, top, bottom) = name_block(b, size, &p.text, &p.mark, false);
            let mut block = svg;
            let mut bottom = bottom;
            // Initials carry the tagline when it fits whole (never cut mid-word).
            if concept == Concept::Initials {
                if let Some(t) = b.tagline.as_deref().map(str::trim).filter(|t| !t.is_empty() && t.chars().count() <= 46) {
                    let ts = size * 0.36;
                    let bf = &b.typography.body.family;
                    let tb = ink_box(bf, 500, ts, 0.0, t);
                    let base = bottom + size * 0.42 - tb.1;
                    block.push_str(&set_line(bf, 500, ts, 0.0, t.trim_end_matches('.'), 0.0, base, &p.sub).0);
                    bottom = base;
                }
            }
            let h = bottom - top;
            let d = (h * 1.3).max(-top * 2.1);
            let cy = (top + bottom) / 2.0;
            format!("{}{}", mark(concept, b, &p, ox + d / 2.0, oy + cy, d), place(&block, ox + d * 1.32, oy))
        }
        // Stacked: the mark centred above the name (long names, badge, symbol).
        _ => {
            let size = if stacked { 52.0 } else { 56.0 };
            let (svg, w, top, _bottom) = name_block(b, size, &p.text, &p.mark, true);
            let m = if concept == Concept::Symbol { 150.0 } else { 140.0 };
            let mp = if concept == Concept::Badge && v == Variant::Reversed { Pal { text: p.mark.clone(), ..p.clone() } } else { p.clone() };
            let gap = m * 0.24;
            format!("{}{}", mark(concept, b, &mp, ox, oy - m / 2.0, m), place(&svg, ox - w / 2.0, oy + m * 0.0 + gap - top))
        }
    }
}

fn wrap(content: &str, vb: (f32, f32, f32, f32)) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}">{content}</svg>"#, x = vb.0, y = vb.1, w = vb.2, h = vb.3)
}

/// Text → paths, tight viewBox with padding. The result needs no fonts.
/// `pad` is clear space as a share of the artwork's shorter side, so every
/// concept gets the same visual breathing room whatever its proportions.
fn outline(content: &str, pad: f32, square: bool) -> Result<String> {
    let probe = tree(&wrap(content, (0.0, 0.0, 2400.0, 1200.0)))?;
    let bb = probe.root().abs_stroke_bounding_box();
    let pad = (bb.width().min(bb.height()) * pad).clamp(8.0, 64.0);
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
    let mut svg = outline(&content(concept, b, variant), if variant == Variant::Icon { 0.08 } else { 0.2 }, variant == Variant::Icon)?;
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

/// `viewBox` of an SVG document as (x, y, w, h).
fn view_box(svg: &str) -> Option<(f32, f32, f32, f32)> {
    let open = &svg[svg.find("<svg")?..];
    let open = &open[..open.find('>')?];
    let i = open.find("viewBox=")? + 9;
    let q = open.as_bytes().get(i - 1).copied()? as char;
    let rest = &open[i..];
    let v: Vec<f32> = rest[..rest.find(q)?].split(|c: char| c == ' ' || c == ',').filter(|t| !t.is_empty()).filter_map(|t| t.parse().ok()).collect();
    (v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).then(|| (v[0], v[1], v[2], v[3]))
}

/// The children of the root `<svg>` element.
fn svg_body(svg: &str) -> Option<&str> {
    let start = svg.find("<svg")?;
    let open_end = start + svg[start..].find('>')? + 1;
    let close = svg.rfind("</svg>")?;
    (close >= open_end).then(|| &svg[open_end..close])
}

/// A lockup from an outside mark (a traced drawing): the mark centred above the
/// name, which is set in the brand's heading face and outlined. The mark keeps
/// its own colours; `LogoKit::from_lockup` snaps them to the palette afterwards.
pub fn lockup_with_mark(b: &BrandStandards, mark_svg: &str) -> Result<String> {
    let (vx, vy, vw, vh) = view_box(mark_svg).ok_or_else(|| PrintError::Render("the mark has no viewBox".into()))?;
    let body = svg_body(mark_svg).ok_or_else(|| PrintError::Render("the mark isn't an SVG".into()))?;
    let p = palette(b, Variant::Primary);
    let (ox, oy) = (300.0f32, 300.0f32);
    let stacked = name_lines(&b.name).len() > 1 && split_name(&b.name).1.is_none();
    let size = if stacked { 52.0 } else { 56.0 };
    let (name, w, top, _bottom) = name_block(b, size, &p.text, &p.mark, true);
    let m = 150.0f32;
    let k = m / vw.max(vh);
    let (mx, my) = (ox - vw * k / 2.0, oy - m / 2.0 - vh * k / 2.0);
    let gap = m * 0.24;
    let content = format!(
        r#"<g transform="translate({mx:.2} {my:.2}) scale({k:.5}) translate({:.2} {:.2})">{body}</g><g transform="translate({:.2} {:.2})">{name}</g>"#,
        -vx,
        -vy,
        ox - w / 2.0,
        oy + gap - top
    );
    outline(&content, 0.2, false)
}

/// "Aa" plus a line of text in the brand's heading face, outlined: a type
/// specimen that needs no web fonts to display.
pub fn type_sample(b: &BrandStandards, text: &str) -> Result<String> {
    let hf = &b.typography.heading.family;
    let hw = heavy(&b.typography.heading);
    let ink = tok(b, "ink");
    let (aa, bx) = set_line(hf, hw, 120.0, -1.5, "Aa", 0.0, 120.0, &ink);
    let line: String = text.chars().take(28).collect();
    let (t, _) = set_line(hf, hw, 34.0, 0.0, &line, bx.2 + 36.0, 120.0, &tok(b, "primary"));
    outline(&format!("{aa}{t}"), 0.08, false)
}

/// Five concepts in primary colours, for the owner to choose from.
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
    fn lockup_sets_the_name_under_an_outside_mark() {
        let mut b = BrandStandards::default();
        b.name = "Northwind Climbing Co".into();
        let mark = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="10 20 200 160"><path fill="#c2502a" d="M10 180 L110 20 L210 180 Z"/></svg>"##;
        let svg = lockup_with_mark(&b, mark).unwrap();
        assert!(!svg.contains("<text"), "the name is outlined");
        let t = tree(&svg).unwrap();
        let bb = t.root().abs_stroke_bounding_box();
        assert!(bb.height() > bb.width() * 0.5, "stacked: mark above the name");
        // It becomes a full kit, icon included.
        let kit = LogoKit::from_lockup(&b, &svg).unwrap();
        assert!(!kit.icon.is_empty() && !kit.reversed.is_empty());
        assert!(lockup_with_mark(&b, "<svg><path d='M0 0h1v1z'/></svg>").is_err(), "no viewBox");
    }

    #[test]
    fn type_sample_is_outlined() {
        let b = BrandStandards::default();
        let svg = type_sample(&b, "Northwind").unwrap();
        assert!(!svg.contains("<text") && svg.contains("<path"));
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
        assert_eq!(concepts(&b).unwrap().len(), 5);
        let vs = variants(&b, Concept::Monogram).unwrap();
        assert_eq!(vs.len(), 4);
        let icon = &vs[3];
        let t = crate::tree(&icon.svg).unwrap();
        assert!((t.size().width() - t.size().height()).abs() < 0.5, "icon is square");
        assert_eq!(initials("harbour bakery & co", 2), "HB");
    }

    #[test]
    fn lockups_split_names_and_pick_industry_symbols() {
        assert_eq!(split_name("Northwind Climbing Co"), ("Northwind".to_string(), Some("Climbing Co".to_string())));
        assert_eq!(split_name("Harbour Bakery"), ("Harbour".to_string(), Some("Bakery".to_string())));
        assert_eq!(split_name("Juggernaught").1, None);
        assert_eq!(split_name("Northwind Climbing & Mountaineering Cooperative of Vancouver Island").1, None, "long names stack instead");
        let mut b = BrandStandards::default();
        b.name = "Harbour Bakery".into();
        assert_eq!(symbol_for(&b), Symbol::Wheat, "the trade beats the scenery word");
        b.name = "Northwind Climbing Co".into();
        assert_eq!(symbol_for(&b), Symbol::Mountain);
        b.name = "Blue Fern".into();
        b.tagline = Some("Garden design on the coast".into());
        assert_eq!(symbol_for(&b), Symbol::Spark, "design is a trade word");
        b.tagline = Some("Native plants by the sea".into());
        assert_eq!(symbol_for(&b), Symbol::Leaf);
        b.tagline = None;
        assert_eq!(symbol_for(&b), Symbol::Abstract);
        // Deterministic: same brand, same files.
        let a = logo(&b, Concept::Symbol, Variant::Primary).unwrap().svg;
        assert_eq!(a, logo(&b, Concept::Symbol, Variant::Primary).unwrap().svg);
        // The descriptor is justified to the name's width (within a few %).
        b.name = "Northwind Climbing Co".into();
        let (_, w, _, _) = name_block(&b, 96.0, "#000000", "#000000", false);
        let main = ink_box(&b.typography.heading.family, 700, 96.0, optical_track(96.0) * 96.0, "Northwind");
        assert!((w - (main.2 - main.0)).abs() / w < 0.04, "{w} vs {}", main.2 - main.0);
    }
}

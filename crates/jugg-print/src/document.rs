//! One-page printed documents (flyers, posters, notices, menus, postcards) at any
//! paper size, from the brand: print PDF with 3 mm bleed plus a PNG preview.
//!
//! Text is measured with the real fonts and wrapped by width; headline, body and
//! button shrink together to a readable floor. Everything sits inside a safe area
//! (margin past the trim), and if the copy can't fit, the error says what to cut.

use crate::book::embed;
use crate::logo::{best_on, tok, LogoKit};
use crate::text::{font, wrap_balanced, Style};
use crate::{esc, pdf_from_svgs, png_fit, PrintError, Result};
use jugg_brand::BrandStandards;

/// Bleed past the trim on every side.
pub const BLEED_MM: f32 = 3.0;
const PT_PER_MM: f32 = 72.0 / 25.4;

/// Named paper sizes (portrait width × height, mm).
pub const PAPER: [(&str, &str, f32, f32); 12] = [
    ("a3", "A3", 297.0, 420.0),
    ("a4", "A4", 210.0, 297.0),
    ("a5", "A5", 148.0, 210.0),
    ("a6", "A6", 105.0, 148.0),
    ("dl", "DL (rack card / leaflet)", 99.0, 210.0),
    ("letter", "US Letter", 215.9, 279.4),
    ("legal", "US Legal", 215.9, 355.6),
    ("tabloid", "Tabloid (11 × 17 in)", 279.4, 431.8),
    ("postcard", "Postcard (4 × 6 in)", 101.6, 152.4),
    ("5x7", "5 × 7 in", 127.0, 177.8),
    ("18x24", "Poster 18 × 24 in", 457.2, 609.6),
    ("24x36", "Poster 24 × 36 in", 609.6, 914.4),
];

/// A paper size by name, turned for `landscape`. Returns (label, width mm, height mm).
pub fn paper(name: &str, landscape: bool) -> Option<(String, f32, f32)> {
    let (_, label, w, h) = PAPER.iter().find(|p| p.0.eq_ignore_ascii_case(name.trim()))?;
    let (w, h) = if landscape { (*h, *w) } else { (*w, *h) };
    Some((format!("{label}{}", if landscape { ", landscape" } else { "" }), w, h))
}

#[derive(Debug, Clone, Default)]
pub struct DocumentInput {
    /// What it's for (kept in the file title and metadata).
    pub purpose: String,
    pub headline: String,
    pub body: Option<String>,
    pub cta: Option<String>,
    /// Small lines at the foot: address, phone, website, hours.
    pub details: Vec<String>,
    /// `light` (paper ground, default), `dark` (ink) or `accent` (primary).
    pub tone: Option<String>,
    /// Optional photo (bytes, mime) across the top part of the page.
    pub photo: Option<(Vec<u8>, String)>,
    pub logo: Option<LogoKit>,
}

pub struct Document {
    pub pdf: Vec<u8>,
    pub preview_png: Vec<u8>,
    pub svg: String,
}

struct Laid {
    head: (f32, Vec<String>),
    body: Option<(f32, Vec<String>)>,
    cta: Option<(f32, f32, f32)>,
}

/// Lay out one page at `w_mm` × `h_mm` (trim size).
pub fn document(b: &BrandStandards, input: &DocumentInput, w_mm: f32, h_mm: f32) -> Result<Document> {
    if !(50.0..=1500.0).contains(&w_mm) || !(50.0..=1500.0).contains(&h_mm) {
        return Err(PrintError::Fit(format!("{w_mm:.0} × {h_mm:.0} mm isn't a size we print: each side must be between 50 and 1500 mm.")));
    }
    let bleed = BLEED_MM * PT_PER_MM;
    let (tw, th) = (w_mm * PT_PER_MM, h_mm * PT_PER_MM);
    let (w, h) = (tw + 2.0 * bleed, th + 2.0 * bleed);
    let base = tw.min(th);
    // Safe area: a margin past the trim (never under 5 mm).
    let m = bleed + (base * 0.08).max(5.0 * PT_PER_MM);
    let max_w = w - 2.0 * m;

    let tone = input.tone.as_deref().unwrap_or("light");
    let (ink, surface, primary, pink) = (tok(b, "ink"), tok(b, "surface"), tok(b, "primary"), tok(b, "primary-ink"));
    let (bg, fg) = match tone {
        "dark" => (ink.clone(), surface.clone()),
        "accent" => (primary.clone(), pink.clone()),
        _ => (surface.clone(), ink.clone()),
    };
    let contrast = |a: &str, c: &str| jugg_brand::contrast_ratio(a, c).unwrap_or(1.0);
    let cta_bg = if tone == "accent" { ink.clone() } else if contrast(&primary, &bg) >= 3.0 { primary.clone() } else { fg.clone() };
    let cta_fg = if cta_bg == primary && contrast(&pink, &cta_bg) >= 4.5 { pink.clone() } else { best_on(b, &cta_bg) };
    let heading = Style { family: &b.typography.heading.family, weight: 700, tracking: -0.02 };
    let body = Style { family: &b.typography.body.family, weight: 400, tracking: 0.0 };
    let label_style = Style { family: &b.typography.body.family, weight: 700, tracking: 0.0 };
    let small = Style { family: &b.typography.body.family, weight: 500, tracking: 0.0 };
    let (hf, bf) = (font(heading.family), font(body.family));

    let mut out = String::new();
    // A band of the brand colour along the top edge (into the bleed) on light pages.
    if tone == "light" {
        out.push_str(&format!(r#"<rect x="0" y="0" width="{w:.2}" height="{:.2}" fill="{primary}"/>"#, bleed + base * 0.025));
    }
    let mut top = m;
    if let Some((bytes, mime)) = &input.photo {
        use base64::Engine;
        let ph = (h - 2.0 * bleed) * 0.42;
        out.push_str(&format!(
            r#"<image x="0" y="0" width="{w:.2}" height="{:.2}" preserveAspectRatio="xMidYMid slice" href="data:{mime};base64,{}"/>"#,
            ph + bleed,
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
        top = bleed + ph + base * 0.05;
    }

    // Logo, top left of the text area.
    let kit = match &input.logo {
        Some(k) => k.clone(),
        None => LogoKit::generated(b)?,
    };
    let lockup = kit.lockup_on(b, &bg);
    let logo_h = base * 0.09;
    let logo_w = (logo_h * crate::logo::aspect(&lockup)).min(max_w * 0.6);
    out.push_str(&embed(&lockup, m, top, logo_w, logo_h));
    top += logo_h + base * 0.06;

    // Foot: contact details, smallest text on the page (but never under 7 pt).
    let detail_size = (base * 0.022).max(7.0);
    let details: Vec<String> = input.details.iter().map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).take(6).collect();
    let mut foot_lines: Vec<String> = Vec::new();
    for d in &details {
        match wrap_balanced(d, small, detail_size, max_w, 2) {
            Some(lines) => foot_lines.extend(lines),
            None => return Err(PrintError::Fit(format!("The detail line “{d}” is too long for this size. Shorten it."))),
        }
    }
    let foot_h = if foot_lines.is_empty() { 0.0 } else { foot_lines.len() as f32 * detail_size * 1.45 + base * 0.04 };
    let bottom = h - m - foot_h;
    let room = bottom - top;

    let head_start = base * 0.1;
    let body_start = base * 0.032;
    let body_floor = (base * 0.02).max(8.0);
    let layout = |k: f32| -> Option<Laid> {
        let hs = head_start * k;
        let head = (hs, wrap_balanced(input.headline.trim(), heading, hs, max_w, 5)?);
        let mut height = head.1.len() as f32 * hs * 1.06;
        let body_fit = match input.body.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => {
                let bs = (body_start * k).max(body_floor);
                let mut lines = Vec::new();
                for para in t.split('\n').map(str::trim).filter(|p| !p.is_empty()) {
                    if !lines.is_empty() {
                        lines.push(String::new());
                    }
                    lines.extend(wrap_balanced(para, body, bs, max_w * 0.94, 40)?);
                }
                height += hs * 0.5 + lines.len() as f32 * bs * 1.45;
                Some((bs, lines))
            }
            None => None,
        };
        let cta = match input.cta.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => {
                let ch = (hs * 0.55).max(base * 0.055);
                let ls = ch * 0.4;
                let cw = label_style.width(ls, t) + ch * 1.3;
                if cw > max_w {
                    return None;
                }
                height += hs * 0.6 + ch;
                Some((ch, ls, cw))
            }
            None => None,
        };
        (height <= room).then_some(Laid { head, body: body_fit, cta })
    };
    let laid = (0..=10).map(|i| 1.0 - i as f32 * 0.06).find_map(layout).ok_or_else(|| {
        PrintError::Fit(format!(
            "The words don't fit {w_mm:.0} × {h_mm:.0} mm at a readable size. Shorten the headline{} or choose a bigger size.",
            if input.body.is_some() { " or the body copy" } else { "" }
        ))
    })?;

    let mut y = top;
    let (hs, lines) = &laid.head;
    y += hs * 0.82;
    for l in lines {
        out.push_str(&format!(r#"<text x="{m:.2}" y="{y:.2}" font-family="{hf}" font-weight="700" font-size="{hs:.2}" letter-spacing="{:.2}" fill="{fg}">{}</text>"#, hs * heading.tracking, esc(l)));
        y += hs * 1.06;
    }
    y -= hs * 1.06;
    y += hs * 0.26;
    if let Some((bs, bl)) = &laid.body {
        y += hs * 0.5;
        for l in bl {
            y += bs * 1.45;
            if !l.is_empty() {
                out.push_str(&format!(r#"<text x="{m:.2}" y="{:.2}" font-family="{bf}" font-size="{bs:.2}" fill="{fg}" fill-opacity="0.88">{}</text>"#, y - bs * 0.4, esc(l)));
            }
        }
    }
    if let (Some((ch, ls, cw)), Some(cta)) = (laid.cta, input.cta.as_deref()) {
        let cy = y + hs * 0.6;
        out.push_str(&format!(
            r#"<rect x="{m:.2}" y="{cy:.2}" width="{cw:.2}" height="{ch:.2}" rx="{:.2}" fill="{cta_bg}"/><text x="{:.2}" y="{:.2}" text-anchor="middle" font-family="{bf}" font-weight="700" font-size="{ls:.2}" fill="{cta_fg}">{}</text>"#,
            ch / 2.0,
            m + cw / 2.0,
            cy + ch / 2.0 + ls * 0.36,
            esc(cta.trim())
        ));
    }
    if !foot_lines.is_empty() {
        let mut fy = bottom + base * 0.04;
        out.push_str(&format!(r#"<rect x="{m:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{fg}" fill-opacity="0.25"/>"#, bottom + base * 0.012, max_w, (base * 0.002).max(0.5)));
        for l in &foot_lines {
            fy += detail_size * 1.45;
            out.push_str(&format!(r#"<text x="{m:.2}" y="{:.2}" font-family="{bf}" font-weight="500" font-size="{detail_size:.2}" fill="{fg}" fill-opacity="0.8">{}</text>"#, fy - detail_size * 0.4, esc(l)));
        }
    }
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.2}" height="{h:.2}" viewBox="0 0 {w:.2} {h:.2}"><rect width="{w:.2}" height="{h:.2}" fill="{bg}"/>{out}</svg>"#);
    let title = if input.purpose.trim().is_empty() { b.name.clone() } else { format!("{} · {}", b.name, input.purpose.trim()) };
    let pdf = pdf_from_svgs(std::slice::from_ref(&svg), w, h, bleed, &title)?;
    // The preview shows the trimmed page (no bleed).
    let trimmed = svg.replacen(&format!(r#"viewBox="0 0 {w:.2} {h:.2}""#), &format!(r#"viewBox="{bleed:.2} {bleed:.2} {tw:.2} {th:.2}""#), 1).replacen(&format!(r#"width="{w:.2}" height="{h:.2}" viewBox"#), &format!(r#"width="{tw:.2}" height="{th:.2}" viewBox"#), 1);
    let preview_png = png_fit(&trimmed, 1400)?;
    Ok(Document { pdf, preview_png, svg })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logo::Concept;

    #[test]
    fn papers_render_inside_the_safe_area() {
        let mut b = BrandStandards::default();
        b.name = "Harbour Bakery".into();
        let kit = LogoKit::from_concept(&b, Concept::Monogram).unwrap();
        let input = DocumentInput {
            purpose: "Window poster for the summer menu".into(),
            headline: "Summer menu is here".into(),
            body: Some("Peach galettes, iced coffee and rye sourdough every morning.\nOpen 7am to 3pm, Tuesday to Sunday.".into()),
            cta: Some("Order ahead online".into()),
            details: vec!["12 Wharf Street, Victoria".into(), "harbourbakery.ca · 250 555 0134".into()],
            tone: None,
            photo: None,
            logo: Some(kit),
        };
        for (name, landscape) in [("a4", false), ("letter", false), ("dl", false), ("postcard", true), ("24x36", false)] {
            let (_, wmm, hmm) = paper(name, landscape).unwrap();
            for tone in ["light", "dark", "accent"] {
                let doc = document(&b, &DocumentInput { tone: Some(tone.into()), ..input.clone() }, wmm, hmm).unwrap();
                assert!(doc.pdf.starts_with(b"%PDF-"), "{name}");
                assert_eq!(String::from_utf8_lossy(&doc.pdf).matches("/TrimBox").count(), 1);
                let bleed = BLEED_MM * PT_PER_MM;
                let (w, h) = (wmm * PT_PER_MM + 2.0 * bleed, hmm * PT_PER_MM + 2.0 * bleed);
                let safe = bleed + 5.0 * PT_PER_MM * 0.99;
                for a in crate::card::tests::text_boxes(&doc.svg) {
                    assert!(a.0 >= safe && a.1 >= safe && a.2 <= w - safe && a.3 <= h - safe, "{name}/{tone}: text {a:?} outside the safe area");
                }
                for word in ["Sunday.", "online", "0134"] {
                    assert!(doc.svg.contains(word), "{name}: {word} dropped");
                }
                if let Ok(dir) = std::env::var("JUGG_PRINT_DUMP") {
                    std::fs::write(format!("{dir}/doc-{name}-{tone}.png"), &doc.preview_png).unwrap();
                }
            }
        }
        // Too much copy for a small card is refused with a reason.
        let (_, w, h) = paper("a6", false).unwrap();
        let huge = DocumentInput { body: Some("word ".repeat(900)), ..input };
        assert!(matches!(document(&b, &huge, w, h), Err(PrintError::Fit(_))));
        assert!(paper("nope", false).is_none());
        assert!(document(&b, &DocumentInput::default(), 10.0, 10.0).is_err());
    }
}

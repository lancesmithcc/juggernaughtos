//! Social post templates at every platform size, from the brand.
//!
//! Text is measured with the real fonts and wrapped by width. The whole block
//! (headline, body, button) shrinks together to a readable floor; if it still
//! doesn't fit the canvas, the post isn't made and the error says what to cut.

use crate::book::embed;
use crate::logo::{best_on, tok, LogoKit};
use crate::text::{fit_text, font, wrap_balanced, Style};
use crate::{esc, png_from_svg, PrintError, Result};
use jugg_brand::BrandStandards;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocialSize {
    Square,
    Portrait,
    Story,
    Link,
}

pub const SOCIAL_SIZES: [(SocialSize, &str, u32, u32); 4] = [
    (SocialSize::Square, "Square post (Instagram, Facebook, LinkedIn)", 1080, 1080),
    (SocialSize::Portrait, "Portrait post (Instagram feed)", 1080, 1350),
    (SocialSize::Story, "Story / Reel cover", 1080, 1920),
    (SocialSize::Link, "Link preview (website, X, LinkedIn)", 1200, 630),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SocialInput {
    pub headline: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub cta: Option<String>,
    /// `dark` (ink background) or `accent` (primary background).
    #[serde(default)]
    pub tone: Option<String>,
    /// Optional photo (JPEG/PNG bytes) behind the text, darkened for contrast.
    #[serde(skip)]
    pub photo: Option<(Vec<u8>, String)>,
    /// The brand's logo kit (its icon goes in the corner); generated kit when absent.
    #[serde(skip)]
    pub logo: Option<LogoKit>,
}

fn contrast(a: &str, b: &str) -> f64 {
    jugg_brand::contrast_ratio(a, b).unwrap_or(1.0)
}

struct Laid {
    head: (f32, Vec<String>),
    body: Option<(f32, Vec<String>)>,
    cta: Option<(f32, f32, f32)>, // pill height, label size, pill width
    height: f32,
}

pub fn social_post(b: &BrandStandards, input: &SocialInput, size: SocialSize) -> Result<(String, Vec<u8>)> {
    let (_, label, wpx, hpx) = SOCIAL_SIZES.iter().find(|s| s.0 == size).copied().unwrap_or(SOCIAL_SIZES[0]);
    let (w, h) = (wpx as f32, hpx as f32);
    let accent = input.tone.as_deref() == Some("accent");
    let (ink, surface, primary, pink) = (tok(b, "ink"), tok(b, "surface"), tok(b, "primary"), tok(b, "primary-ink"));
    let (bg, fg) = if accent { (primary.clone(), pink.clone()) } else { (ink.clone(), surface.clone()) };
    // The button must stand out from the ground (3:1) and its label from the button (4.5:1).
    let cta_bg = if accent {
        ink.clone()
    } else if contrast(&primary, &bg) >= 3.0 {
        primary.clone()
    } else {
        surface.clone()
    };
    let cta_fg = if cta_bg == primary && contrast(&pink, &cta_bg) >= 4.5 { pink.clone() } else { best_on(b, &cta_bg) };
    let heading = Style { family: &b.typography.heading.family, weight: 700, tracking: -0.025 };
    let body = Style { family: &b.typography.body.family, weight: 400, tracking: 0.0 };
    let label_style = Style { family: &b.typography.body.family, weight: 700, tracking: 0.0 };
    let eyebrow_style = Style { family: &b.typography.body.family, weight: 600, tracking: 0.16 };
    let (hf, bf) = (font(heading.family), font(body.family));

    let base = w.min(h);
    let m = base * 0.09;
    let icon = base * 0.09;
    let max_w = w - 2.0 * m;
    let (head_start, head_lines, body_lines) = match size {
        SocialSize::Link => (h * 0.1, 3, 3),
        SocialSize::Story => (base * 0.105, 5, 6),
        _ => (base * 0.085, 4, 5),
    };
    let body_start = head_start * 0.38;
    let body_floor = base * if size == SocialSize::Link { 0.03 } else { 0.026 };

    let mut out = String::new();
    if let Some((bytes, mime)) = &input.photo {
        use base64::Engine;
        out.push_str(&format!(r#"<image x="0" y="0" width="{w}" height="{h}" preserveAspectRatio="xMidYMid slice" href="data:{mime};base64,{}"/>"#, base64::engine::general_purpose::STANDARD.encode(bytes)));
        out.push_str(&format!(r#"<rect width="{w}" height="{h}" fill="{bg}" fill-opacity="0.62"/>"#));
    }

    // Top row: brand name (eyebrow) on the left, the logo icon on the right.
    let kit = match &input.logo {
        Some(k) => k.clone(),
        None => LogoKit::generated(b)?,
    };
    out.push_str(&embed(&kit.icon_on(b, &bg), w - m - icon, m, icon, icon));
    let eyebrow_w = max_w - icon - m * 0.5;
    if let Some((es, el)) = fit_text(&b.name.to_uppercase(), eyebrow_style, base * 0.026, base * 0.018, eyebrow_w, 2) {
        let lh = es * 1.35;
        let first = m + icon / 2.0 - (el.len() as f32 - 1.0) * lh / 2.0 + es * 0.36;
        for (i, l) in el.iter().enumerate() {
            out.push_str(&format!(
                r#"<text x="{m}" y="{:.1}" font-family="{bf}" font-weight="600" font-size="{es:.1}" letter-spacing="{:.2}" fill="{fg}" fill-opacity="0.78">{}</text>"#,
                first + i as f32 * lh,
                es * eyebrow_style.tracking,
                esc(l)
            ));
        }
    }

    // Content: shrink headline, body and button together until they fit.
    let top = m + icon + m * 0.6;
    let room = h - m - top;
    let layout = |k: f32| -> Option<Laid> {
        let hs = head_start * k;
        let head = (hs, wrap_balanced(input.headline.trim(), heading, hs, max_w, head_lines)?);
        let mut height = head.1.len() as f32 * hs * 1.08;
        let body_fit = match input.body.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => {
                let bs = (body_start * k).max(body_floor);
                let lines = wrap_balanced(t, body, bs, max_w * 0.92, body_lines)?;
                height += hs * 0.45 + lines.len() as f32 * bs * 1.45;
                Some((bs, lines))
            }
            None => None,
        };
        let cta = match input.cta.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => {
                let ch = (hs * 0.62).max(base * 0.06);
                let ls = ch * 0.4;
                let cw = label_style.width(ls, t) + ch * 1.3;
                if cw > max_w {
                    return None;
                }
                height += hs * 0.55 + ch;
                Some((ch, ls, cw))
            }
            None => None,
        };
        (height <= room).then_some(Laid { head, body: body_fit, cta, height })
    };
    let laid = (0..=8).map(|i| 1.0 - i as f32 * 0.05).find_map(layout).ok_or_else(|| {
        let words = input.headline.split_whitespace().count();
        PrintError::Fit(format!(
            "The text doesn't fit the {label} ({wpx}×{hpx}) even at the smallest readable size. Shorten the headline (it has {words} words; aim for under {}){}.",
            (words * 2 / 3).max(4),
            if input.body.is_some() { " or cut the body copy" } else { "" }
        ))
    })?;

    let mut y = top + (room - laid.height) / 2.0;
    let (hs, lines) = &laid.head;
    y += hs * 0.8;
    for l in lines {
        out.push_str(&format!(r#"<text x="{m}" y="{y:.1}" font-family="{hf}" font-weight="700" font-size="{hs:.1}" letter-spacing="{:.2}" fill="{fg}">{}</text>"#, hs * heading.tracking, esc(l)));
        y += hs * 1.08;
    }
    y -= hs * 1.08;
    y += hs * 0.28; // descender room under the last headline line
    if let Some((bs, bl)) = &laid.body {
        y += hs * 0.45;
        for l in bl {
            y += bs * 1.45;
            out.push_str(&format!(r#"<text x="{m}" y="{:.1}" font-family="{bf}" font-size="{bs:.1}" fill="{fg}" fill-opacity="0.86">{}</text>"#, y - bs * 0.4, esc(l)));
        }
    }
    if let (Some((ch, ls, cw)), Some(cta)) = (laid.cta, input.cta.as_deref()) {
        let cy = y + hs * 0.55;
        out.push_str(&format!(
            r#"<rect x="{m}" y="{cy:.1}" width="{cw:.1}" height="{ch:.1}" rx="{:.1}" fill="{cta_bg}"/><text x="{:.1}" y="{:.1}" text-anchor="middle" font-family="{bf}" font-weight="700" font-size="{ls:.1}" fill="{cta_fg}">{}</text>"#,
            ch / 2.0,
            m + cw / 2.0,
            cy + ch / 2.0 + ls * 0.36,
            esc(cta.trim())
        ));
    }
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{bg}"/>{out}</svg>"#);
    let png = png_from_svg(&svg, 1.0)?;
    Ok((svg, png))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logo::{ground_contrast, Concept};

    fn northwind() -> BrandStandards {
        let mut b = BrandStandards::default();
        b.name = "Northwind Climbing & Mountaineering Cooperative".into();
        if let Some(c) = b.colors.iter_mut().find(|c| c.slug == "primary") {
            c.hex = "#2b4acb".into();
        }
        b
    }

    #[test]
    fn all_sizes_render_and_book_builds() {
        let mut b = BrandStandards::default();
        b.name = "Harbour Bakery".into();
        b.tagline = Some("Small-batch sourdough on the waterfront".into());
        let kit = LogoKit::from_concept(&b, Concept::Monogram).unwrap();
        let input = SocialInput { headline: "Saturday rye is back".into(), body: Some("Fresh from the oven at 7am. First come, first served.".into()), cta: Some("Order ahead".into()), tone: None, photo: None, logo: Some(kit.clone()) };
        for (size, _, w, h) in SOCIAL_SIZES {
            let (_, png) = social_post(&b, &input, size).unwrap();
            let img = image_size(&png);
            assert_eq!(img, (w, h), "{size:?}");
            if let Ok(dir) = std::env::var("JUGG_PRINT_DUMP") {
                std::fs::write(format!("{dir}/social-{size:?}.png"), &png).unwrap();
            }
        }
        let (pdf, cover) = crate::brand_book(&b, Some("Monogram"), &kit).unwrap();
        assert!(pdf.starts_with(b"%PDF-") && cover.starts_with(&[0x89, b'P']));
        assert_eq!(String::from_utf8_lossy(&pdf).matches("/TrimBox").count(), 7, "seven pages: cover, logo, don'ts, colour, type, voice, imagery");
        if let Ok(dir) = std::env::var("JUGG_PRINT_DUMP") {
            std::fs::write(format!("{dir}/brand-book.pdf"), &pdf).unwrap();
        }
    }

    #[test]
    fn long_copy_stays_on_canvas_and_logo_reads() {
        let b = northwind();
        let kit = LogoKit::from_lockup(&b, &crate::logo::tests::traced_lockup()).unwrap();
        let input = SocialInput {
            headline: "Our brand new outdoor guiding season opens this weekend with routes for every single level".into(),
            body: Some("Book a half-day on coastal granite with certified guides. All gear included, small groups only, and a post-climb coffee at the gym afterwards for everyone.".into()),
            cta: Some("Book your spot today".into()),
            tone: Some("accent".into()),
            photo: None,
            logo: Some(kit.clone()),
        };
        for tone in ["accent", "dark"] {
            for (size, _, w, h) in SOCIAL_SIZES {
                let input = SocialInput { tone: Some(tone.into()), ..input.clone() };
                let (svg, png) = social_post(&b, &input, size).unwrap();
                let (w, h) = (w as f32, h as f32);
                let edge = w.min(h) * 0.05;
                let boxes = crate::card::tests::text_boxes(&svg);
                for (i, a) in boxes.iter().enumerate() {
                    assert!(a.0 >= edge && a.1 >= edge && a.2 <= w - edge && a.3 <= h - edge, "{size:?}/{tone}: text {a:?} off canvas");
                    for o in &boxes[i + 1..] {
                        assert!(!(a.0 < o.2 && o.0 < a.2 && a.1 < o.3 && o.1 < a.3), "{size:?}/{tone}: {a:?} collides with {o:?}");
                    }
                }
                for word in ["level", "everyone.", "today"] {
                    assert!(svg.contains(word), "{size:?}: {word} was dropped");
                }
                let ground = if tone == "accent" { tok(&b, "primary") } else { tok(&b, "ink") };
                assert!(ground_contrast(&kit.icon_on(&b, &ground), &ground) >= 3.0, "{tone}: icon reads on its ground");
                if let Ok(dir) = std::env::var("JUGG_PRINT_DUMP") {
                    std::fs::write(format!("{dir}/social-long-{tone}-{size:?}.png"), &png).unwrap();
                }
            }
        }
        // Text that can't fit is refused with a reason, not cut.
        let huge = SocialInput { headline: "word ".repeat(80), ..input };
        assert!(matches!(social_post(&b, &huge, SocialSize::Link), Err(PrintError::Fit(_))));
    }

    fn image_size(png: &[u8]) -> (u32, u32) {
        (u32::from_be_bytes([png[16], png[17], png[18], png[19]]), u32::from_be_bytes([png[20], png[21], png[22], png[23]]))
    }
}

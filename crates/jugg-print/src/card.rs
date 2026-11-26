//! Standard North American business card: 3.5 × 2 in trim, 0.125 in bleed,
//! a safe margin (≥ 0.125 in) inside the trim. Front = the logo, reversed on the
//! dark field; back = the person's details with the icon.
//!
//! Every line of text is measured with the real fonts, shrunk to a readable
//! floor and wrapped on word boundaries. If something still can't fit, the
//! card isn't made: the error says what to shorten. Nothing is cut.

use crate::book::embed;
use crate::logo::{aspect, LogoKit};
use crate::text::{fit_text, font, Style};
use crate::{esc, pdf_from_svgs, png_from_svg, PrintError, Result};
use jugg_brand::BrandStandards;
use serde::{Deserialize, Serialize};

/// Trim size in points (3.5 × 2 in).
pub const CARD_TRIM_PT: (f32, f32) = (252.0, 144.0);
pub const CARD_BLEED_PT: f32 = 9.0;
/// Safe margin inside the trim: no text or logo closer to the cut.
pub const CARD_SAFE_PT: f32 = 12.0;
/// Smallest type size on the card (pt): anything smaller doesn't read in print.
const FLOOR: f32 = 6.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CardInput {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    /// The brand's logo kit; the brand's generated kit when absent.
    #[serde(skip)]
    pub logo: Option<LogoKit>,
}

pub struct Card {
    pub pdf: Vec<u8>,
    pub front_png: Vec<u8>,
    pub back_png: Vec<u8>,
    pub front_svg: String,
    pub back_svg: String,
    /// Things the agent should tell the owner (an optional element left off).
    pub notes: Vec<String>,
}

fn text_el(x: f32, y: f32, anchor: &str, family: &str, weight: u16, size: f32, tracking: f32, fill: &str, extra: &str, t: &str) -> String {
    format!(
        r#"<text x="{x:.2}" y="{y:.2}" text-anchor="{anchor}" font-family="{f}" font-weight="{weight}" font-size="{size:.2}" letter-spacing="{ls:.3}" fill="{fill}"{extra}>{t}</text>"#,
        f = font(family),
        ls = tracking * size,
        t = esc(t)
    )
}

pub fn business_card(b: &BrandStandards, input: &CardInput) -> Result<Card> {
    let (tw, th) = CARD_TRIM_PT;
    let (w, h) = (tw + 2.0 * CARD_BLEED_PT, th + 2.0 * CARD_BLEED_PT);
    // Safe area (inside the trim).
    let (sx0, sy0) = (CARD_BLEED_PT + CARD_SAFE_PT, CARD_BLEED_PT + CARD_SAFE_PT);
    let (sx1, sy1) = (w - sx0, h - sy0);
    let safe_w = sx1 - sx0;
    let tok = |s: &str| crate::logo::tok(b, s);
    let (ink, ink_soft, surface, primary) = (tok("ink"), tok("ink-soft"), tok("surface"), tok("primary"));
    let heading = Style { family: &b.typography.heading.family, weight: 700, tracking: -0.015 };
    let body = Style { family: &b.typography.body.family, weight: 400, tracking: 0.0 };
    let kit = match &input.logo {
        Some(k) => k.clone(),
        None => LogoKit::generated(b)?,
    };
    let mut notes = Vec::new();

    // ---------------------------------------------------------------- front
    let tagline = b.tagline.as_deref().map(str::trim).filter(|t| !t.is_empty()).and_then(|t| {
        let fit = fit_text(t, body, 7.0, FLOOR, safe_w * 0.86, 2);
        if fit.is_none() {
            notes.push("The brand tagline is too long to sit whole on the card front (two lines at 6 pt), so the front shows the logo alone.".to_string());
        }
        fit
    });
    let lockup = kit.lockup_on(b, &ink);
    let ar = aspect(&lockup);
    let (max_w, max_h) = (tw * 0.62, th * if tagline.is_some() { 0.46 } else { 0.58 });
    let lw = max_w.min(max_h * ar);
    let lh = lw / ar;
    let tag_h = tagline.as_ref().map(|(s, l)| 12.0 + l.len() as f32 * s * 1.35).unwrap_or(0.0);
    let top = (h - lh - tag_h) / 2.0;
    let mut front_body = embed(&lockup, (w - lw) / 2.0, top, lw, lh);
    if let Some((size, lines)) = &tagline {
        for (i, l) in lines.iter().enumerate() {
            front_body.push_str(&text_el(w / 2.0, top + lh + 12.0 + size * 0.95 + i as f32 * size * 1.35, "middle", body.family, 400, *size, 0.0, &surface, r#" fill-opacity="0.78""#, l));
        }
    }
    let front = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{ink}"/>{front_body}</svg>"#);

    // ---------------------------------------------------------------- back
    let icon_size = 26.0;
    let text_w = safe_w - icon_size - 10.0;
    let name = input.name.trim();
    let (name_size, name_lines) = fit_text(name, heading, 12.0, 8.0, text_w, 2)
        .ok_or_else(|| PrintError::Fit(format!("The name \"{name}\" doesn't fit the business card even at 8 pt on two lines. Use a shorter form of the name.")))?;
    let mut back_body = String::new();
    let mut y = sy0 + name_size * 0.76;
    for l in &name_lines {
        back_body.push_str(&text_el(sx0, y, "start", heading.family, 700, name_size, heading.tracking, &ink, "", l));
        y += name_size * 1.12;
    }
    y -= name_size * 1.12;
    if let Some(title) = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        let (ts, tl) = fit_text(title, body, 7.0, FLOOR, text_w, 2)
            .ok_or_else(|| PrintError::Fit(format!("The job title \"{title}\" doesn't fit the business card on two lines at 6 pt. Shorten it (about {} characters fit).", (2.0 * text_w / (FLOOR * 0.5)) as usize)))?;
        y += ts * 1.6;
        for l in &tl {
            back_body.push_str(&text_el(sx0, y, "start", body.family, 400, ts, 0.0, &ink_soft, "", l));
            y += ts * 1.35;
        }
        y -= ts * 1.35;
    }
    let rule_y = y + 7.0;
    back_body.push_str(&format!(r#"<rect x="{sx0}" y="{rule_y:.2}" width="22" height="1.6" fill="{primary}"/>"#));
    back_body.push_str(&embed(&kit.icon_on(b, &surface), sx1 - icon_size, sy0 - 2.0, icon_size, icon_size));

    // Contact details, bottom-aligned; each item may wrap to two lines.
    let items: Vec<&str> = [&input.phone, &input.email, &input.website, &input.address].into_iter().flatten().map(|v| v.trim()).filter(|v| !v.is_empty()).collect();
    let room_top = rule_y + 1.6 + 8.0;
    let mut placed = None;
    let mut size = 7.0f32;
    while placed.is_none() {
        let mut lines: Vec<String> = Vec::new();
        let mut ok = true;
        for it in &items {
            match crate::text::wrap_balanced(it, body, size, safe_w, 2) {
                Some(l) => lines.extend(l),
                None => ok = false,
            }
        }
        let block_top = sy1 - size * 0.25 - (lines.len().max(1) as f32 - 1.0) * size * 1.45 - size * 0.74;
        if ok && (lines.is_empty() || block_top >= room_top) {
            placed = Some((size, lines));
        } else if size <= FLOOR {
            let longest = items.iter().max_by_key(|i| i.chars().count()).copied().unwrap_or_default();
            return Err(PrintError::Fit(format!(
                "The contact details don't fit the back of the business card even at 6 pt. Drop one line (the address is usually the first to go) or shorten \"{longest}\"."
            )));
        } else {
            size = (size - 0.5).max(FLOOR);
        }
    }
    let (cs, clines) = placed.unwrap_or_default();
    for (i, l) in clines.iter().enumerate() {
        let yy = sy1 - cs * 0.25 - (clines.len() - 1 - i) as f32 * cs * 1.45;
        back_body.push_str(&text_el(sx0, yy, "start", body.family, 400, cs, 0.0, &ink, "", l));
    }
    let back = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{surface}"/><rect x="0" y="0" width="{w}" height="{band}" fill="{primary}"/>{back_body}</svg>"#,
        band = CARD_BLEED_PT + 4.0,
    );

    let pdf = pdf_from_svgs(&[front.clone(), back.clone()], w, h, CARD_BLEED_PT, &format!("{} — business card ({})", b.name, input.name))?;
    Ok(Card { pdf, front_png: png_from_svg(&front, 2.0)?, back_png: png_from_svg(&back, 2.0)?, front_svg: front, back_svg: back, notes })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::logo::{ground_contrast, tok};

    /// Every text run's ink box, from the rendered tree.
    pub(crate) fn text_boxes(svg: &str) -> Vec<(f32, f32, f32, f32)> {
        fn walk(g: &svg2pdf::usvg::Group, out: &mut Vec<(f32, f32, f32, f32)>) {
            for n in g.children() {
                match n {
                    svg2pdf::usvg::Node::Group(g) => walk(g, out),
                    svg2pdf::usvg::Node::Text(t) => {
                        let r = t.flattened().abs_bounding_box();
                        out.push((r.x(), r.y(), r.right(), r.bottom()));
                    }
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(crate::tree(svg).unwrap().root(), &mut out);
        out
    }

    fn inside_safe(svg: &str) {
        let (lo_x, lo_y) = (CARD_BLEED_PT + CARD_SAFE_PT - 0.5, CARD_BLEED_PT + CARD_SAFE_PT - 0.5);
        let (hi_x, hi_y) = (CARD_TRIM_PT.0 + CARD_BLEED_PT - CARD_SAFE_PT + 0.5, CARD_TRIM_PT.1 + CARD_BLEED_PT - CARD_SAFE_PT + 0.5);
        let boxes = text_boxes(svg);
        for (i, a) in boxes.iter().enumerate() {
            assert!(a.0 >= lo_x && a.1 >= lo_y && a.2 <= hi_x && a.3 <= hi_y, "text {a:?} leaves the safe area");
            for b in &boxes[i + 1..] {
                let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
                assert!(!overlap, "text {a:?} collides with {b:?}");
            }
        }
    }

    fn northwind() -> BrandStandards {
        let mut b = BrandStandards::default();
        b.name = "Northwind Climbing Co".into();
        b.tagline = Some("Bouldering gym and guided outdoor climbs on Vancouver Island.".into());
        if let Some(c) = b.colors.iter_mut().find(|c| c.slug == "primary") {
            c.hex = "#2b4acb".into();
        }
        b
    }

    #[test]
    fn card_is_a_two_page_print_pdf_on_brand() {
        let mut b = BrandStandards::default();
        b.name = "Harbour Bakery".into();
        b.tagline = Some("Small-batch sourdough on the waterfront".into());
        let card = business_card(&b, &CardInput { name: "Ada Baker".into(), title: Some("Head baker".into()), email: Some("ada@harbour.test".into()), phone: Some("+1 250 555 0100".into()), ..Default::default() }).unwrap();
        assert!(card.pdf.starts_with(b"%PDF-"));
        let s = String::from_utf8_lossy(&card.pdf);
        assert_eq!(s.matches("/Type /Page\n").count() + s.matches("/Type /Page ").count() + s.matches("/Type /Page/").count(), 2, "two pages");
        assert!(s.contains("/TrimBox"), "trim box set for the printer");
        assert!(card.front_png.starts_with(&[0x89, b'P', b'N', b'G']));
        if let Ok(dir) = std::env::var("JUGG_PRINT_DUMP") {
            std::fs::write(format!("{dir}/card.pdf"), &card.pdf).unwrap();
            std::fs::write(format!("{dir}/front.png"), &card.front_png).unwrap();
            std::fs::write(format!("{dir}/back.png"), &card.back_png).unwrap();
        }
        // Only brand colours in the layout.
        for svg in [&card.front_svg, &card.back_svg] {
            let findings = jugg_brand::lint_css(&b, &svg.replace("fill=\"", "fill:").replace("\"/>", ";"));
            assert!(findings.iter().all(|f| f.rule != "brand.color.off_palette"), "{findings:?}");
            inside_safe(svg);
        }
        // Text is escaped.
        let evil = business_card(&b, &CardInput { name: "<script>x</script>".into(), ..Default::default() }).unwrap();
        assert!(!evil.back_svg.contains("<script>"));
    }

    #[test]
    fn traced_lockup_long_details_fit_and_read_on_dark() {
        let b = northwind();
        let kit = LogoKit::from_lockup(&b, &crate::logo::tests::traced_lockup()).unwrap();
        let input = CardInput {
            name: "Alexandria Montgomery-Fitzwilliam".into(),
            title: Some("Director of Outdoor Programs and Community Partnerships".into()),
            phone: Some("+1 250 555 0142".into()),
            email: Some("alexandria.montgomery-fitzwilliam@northwindclimbingcooperative.ca".into()),
            website: Some("northwindclimbing.ca".into()),
            address: Some("1200 Industrial Way, Unit 4, Nanaimo, British Columbia V9S 5L1".into()),
            logo: Some(kit.clone()),
        };
        let card = business_card(&b, &input).unwrap();
        inside_safe(&card.front_svg);
        inside_safe(&card.back_svg);
        // The logo on the dark front holds 3:1 against the field.
        assert!(ground_contrast(&kit.lockup_on(&b, &tok(&b, "ink")), &tok(&b, "ink")) >= 3.0);
        assert!(!card.front_svg.contains(r#"preserveAspectRatio="xMidYMid meet" href"#), "logo placed by its own aspect, not in a square box");
        // Nothing was cut: every word of the long details is on the card.
        for word in ["Partnerships", "V9S", "5L1", "northwindclimbingcooperative.ca"] {
            assert!(card.back_svg.contains(word), "{word} missing");
        }
        // Long business name: the generated kit stacks and still fits.
        let mut long = b.clone();
        long.name = "Northwind Climbing & Mountaineering Cooperative of Vancouver Island".into();
        long.tagline = Some("Bouldering gym, guided outdoor climbs, youth programs and avalanche courses across the whole island".into());
        let c2 = business_card(&long, &CardInput { logo: None, ..input.clone() }).unwrap();
        inside_safe(&c2.front_svg);
        if let Ok(dir) = std::env::var("JUGG_PRINT_DUMP") {
            std::fs::write(format!("{dir}/card-traced-front.png"), &card.front_png).unwrap();
            std::fs::write(format!("{dir}/card-traced-back.png"), &card.back_png).unwrap();
            std::fs::write(format!("{dir}/card-long-front.png"), &c2.front_png).unwrap();
            std::fs::write(format!("{dir}/card-long-back.png"), &c2.back_png).unwrap();
        }
    }

    #[test]
    fn impossible_text_is_an_error_not_a_cut() {
        let b = northwind();
        let e = business_card(&b, &CardInput { name: "Ada".into(), title: Some("word ".repeat(60)), ..Default::default() }).err().expect("must refuse");
        assert!(matches!(e, PrintError::Fit(_)), "{e}");
        assert!(e.to_string().contains("job title"));
    }
}

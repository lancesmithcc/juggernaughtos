//! Measured text: real shaped widths from the same fonts the renderer uses,
//! word wrapping by width (never by character count), shrink-to-fit with a
//! readable floor, and brand-font availability checks.

use crate::{esc, fontdb, tree};
use jugg_brand::BrandStandards;

/// `font-family` attribute value for a brand family: the family first, then the
/// bundled sans (never the system serif) when it isn't installed.
pub(crate) fn font(family: &str) -> String {
    esc(&format!("'{}', sans-serif", family.replace(['\'', '"'], "")))
}

/// Is this family installed (bundled, Google Fonts mirror, or system)?
pub fn font_available(family: &str) -> bool {
    let want = family.trim();
    fontdb().faces().any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(want)))
}

/// Brand families that aren't installed here; renders use the bundled Plus
/// Jakarta Sans in their place.
pub fn missing_brand_fonts(b: &BrandStandards) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in [&b.typography.heading.family, &b.typography.body.family] {
        if !f.trim().is_empty() && !font_available(f) && !out.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

/// One sentence for the agent when brand fonts are missing (None when all are installed).
pub fn font_finding(b: &BrandStandards) -> Option<String> {
    let missing = missing_brand_fonts(b);
    let many = missing.len() > 1;
    (!missing.is_empty()).then(|| {
        format!(
            "Heads up: the brand font{} {} {} installed on this box, so these files use Plus Jakarta Sans in {} place. Install the brand fonts, then make them again for an exact match.",
            if many { "s" } else { "" },
            missing.join(" and "),
            if many { "aren't" } else { "isn't" },
            if many { "their" } else { "its" }
        )
    })
}

/// Measured width of one line of text (ink extent, user units).
pub fn text_width(family: &str, weight: u16, size: f32, letter_spacing: f32, text: &str) -> f32 {
    if text.trim().is_empty() {
        return 0.0;
    }
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200000" height="4000" viewBox="0 0 200000 4000"><text x="10" y="2000" font-family="{}" font-weight="{weight}" font-size="{size}" letter-spacing="{letter_spacing}">{}</text></svg>"#,
        font(family),
        esc(text)
    );
    tree(&svg).map(|t| t.root().abs_bounding_box().width()).unwrap_or(text.chars().count() as f32 * size * 0.6)
}

/// Ink bounds of one line set at the origin (x = 0 on the baseline):
/// (left, top, right, bottom); top is negative (above the baseline). Lets
/// layouts align and centre on what's actually drawn, not on the em box.
pub fn ink_box(family: &str, weight: u16, size: f32, letter_spacing: f32, text: &str) -> (f32, f32, f32, f32) {
    let fallback = (0.0, -size * 0.7, text.chars().count() as f32 * size * 0.6, 0.0);
    if text.trim().is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200000" height="8000" viewBox="0 0 200000 8000"><text x="1000" y="4000" font-family="{}" font-weight="{weight}" font-size="{size}" letter-spacing="{letter_spacing}">{}</text></svg>"#,
        font(family),
        esc(text)
    );
    match tree(&svg) {
        Ok(t) => {
            let b = t.root().abs_bounding_box();
            if b.width() > 0.0 {
                (b.x() - 1000.0, b.y() - 4000.0, b.right() - 1000.0, b.bottom() - 4000.0)
            } else {
                fallback
            }
        }
        Err(_) => fallback,
    }
}

/// A text style for measuring and wrapping.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Style<'a> {
    pub family: &'a str,
    pub weight: u16,
    /// Letter spacing as a share of the font size.
    pub tracking: f32,
}

impl Style<'_> {
    pub fn width(&self, size: f32, text: &str) -> f32 {
        text_width(self.family, self.weight, size, self.tracking * size, text)
    }
}

/// Greedy wrap by measured width. A token wider than the line (an email, a URL)
/// breaks only after `-` `/` `.` `@` `,`; if a piece still doesn't fit the wrap
/// fails (None) instead of cutting it.
pub(crate) fn wrap_measured(text: &str, style: Style, size: f32, max_w: f32) -> Option<Vec<String>> {
    // (piece, glued to the previous piece without a space)
    let mut pieces: Vec<(String, bool)> = Vec::new();
    for w in text.split_whitespace() {
        if style.width(size, w) <= max_w {
            pieces.push((w.to_string(), false));
            continue;
        }
        let mut part = String::new();
        let mut first = true;
        for ch in w.chars() {
            part.push(ch);
            if matches!(ch, '-' | '/' | '.' | '@' | ',') {
                pieces.push((std::mem::take(&mut part), !first));
                first = false;
            }
        }
        if !part.is_empty() {
            pieces.push((part, !first));
        }
    }
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for (p, glued) in pieces {
        let candidate = if line.is_empty() { p.clone() } else if glued { format!("{line}{p}") } else { format!("{line} {p}") };
        if !line.is_empty() && style.width(size, &candidate) > max_w {
            lines.push(std::mem::take(&mut line));
            line = p;
        } else {
            line = candidate;
        }
        if style.width(size, &line) > max_w {
            return None;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    Some(lines)
}

/// Wrap into at most `max_lines`, evening the lines out so the last one isn't a
/// lonely word. None if it can't fit at this size.
pub(crate) fn wrap_balanced(text: &str, style: Style, size: f32, max_w: f32, max_lines: usize) -> Option<Vec<String>> {
    let first = wrap_measured(text, style, size, max_w)?;
    if first.len() > max_lines {
        return None;
    }
    if first.len() < 2 {
        return Some(first);
    }
    let (mut lo, mut hi) = (max_w * 0.4, max_w);
    let mut best = first.clone();
    for _ in 0..7 {
        let mid = (lo + hi) / 2.0;
        match wrap_measured(text, style, size, mid) {
            Some(l) if l.len() == first.len() => {
                best = l;
                hi = mid;
            }
            _ => lo = mid,
        }
    }
    Some(best)
}

/// Largest size in `[floor, start]` (5% steps) at which `text` wraps into
/// `max_lines` lines no wider than `max_w`.
pub(crate) fn fit_text(text: &str, style: Style, start: f32, floor: f32, max_w: f32, max_lines: usize) -> Option<(f32, Vec<String>)> {
    let mut size = start;
    loop {
        if let Some(lines) = wrap_balanced(text, style, size, max_w, max_lines) {
            return Some((size, lines));
        }
        if size <= floor {
            return None;
        }
        size = (size * 0.95).max(floor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_and_wraps_by_width() {
        let s = Style { family: "Plus Jakarta Sans", weight: 400, tracking: 0.0 };
        let a = s.width(10.0, "iiii");
        let b = s.width(10.0, "WWWW");
        assert!(b > a * 2.0, "real glyph widths, not char counts: {a} vs {b}");
        let lines = wrap_measured("alexandria.montgomery-fitzwilliam@northwindclimbingcooperative.ca", s, 7.0, 150.0).unwrap();
        assert!(lines.len() >= 2 && lines.iter().all(|l| s.width(7.0, l) <= 150.0));
        assert_eq!(lines.concat(), "alexandria.montgomery-fitzwilliam@northwindclimbingcooperative.ca", "no characters lost, no spaces added");
        assert!(fit_text("Supercalifragilisticexpialidocious", s, 20.0, 18.0, 40.0, 3).is_none(), "won't cut a word that can't fit");
        let (_, l) = fit_text("Our brand new outdoor season opens this weekend", s, 40.0, 20.0, 400.0, 3).unwrap();
        assert!(l.len() <= 3);
    }
}

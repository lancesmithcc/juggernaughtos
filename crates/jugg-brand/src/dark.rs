//! Dark mode: the same brand on a dark ground. A dark palette uses the same slugs
//! as the light one (ink, surface, primary, ...) so everything made from tokens
//! switches by swapping the set. It's derived from the light palette (hues kept,
//! lightness flipped and tuned until every text pair passes WCAG AA), then can be
//! adjusted by hand like any colour.

use crate::{contrast_ratio, BrandStandards, ColorToken};

fn rgb(hex: &str) -> Option<(f32, f32, f32)> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|x| x as f32 / 255.0);
    Some((v(0)?, v(2)?, v(4)?))
}

fn hsl(hex: &str) -> Option<(f32, f32, f32)> {
    let (r, g, b) = rgb(hex)?;
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    if d < 1e-6 {
        return Some((0.0, 0.0, l));
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if mx == r { 60.0 * ((g - b) / d).rem_euclid(6.0) } else if mx == g { 60.0 * ((b - r) / d + 2.0) } else { 60.0 * ((r - g) / d + 4.0) };
    Some((h, s.min(1.0), l))
}

fn hex(h: f32, s: f32, l: f32) -> String {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h.rem_euclid(360.0) / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to(r), to(g), to(b))
}

/// Lighten `src` (keeping its hue) until it holds `ratio` against `ground`.
fn lift(src: &str, ground: &str, ratio: f64, min_l: f32) -> String {
    let (h, s, l) = hsl(src).unwrap_or((0.0, 0.0, 0.5));
    let mut l = l.max(min_l);
    let mut out = hex(h, s, l);
    while contrast_ratio(&out, ground).unwrap_or(0.0) < ratio && l < 0.97 {
        l += 0.02;
        out = hex(h, s, l);
    }
    out
}

/// A dark palette for `b`, same slugs as its light one.
pub fn derive_dark(b: &BrandStandards) -> Vec<ColorToken> {
    let get = |slug: &str| b.color(slug).map(str::to_string);
    let primary = get("primary").unwrap_or_else(|| "#c2502a".into());
    // The ground: a very dark neutral, faintly tinted toward the primary's hue.
    let (ph, ps, _) = hsl(&primary).unwrap_or((30.0, 0.5, 0.5));
    let tint = (ps * 0.25).min(0.18);
    let surface = hex(ph, tint, 0.085);
    let raised = hex(ph, tint, 0.13);
    let line = hex(ph, tint, 0.24);
    let ink = hex(ph, (ps * 0.12).min(0.1), 0.94);
    let soft = lift(&hex(ph, (ps * 0.1).min(0.08), 0.68), &surface, 4.5, 0.6);
    // Brand colours keep their hue and are lifted until they read on the dark ground:
    // primary and secondary for links, icons and large type; accent as a fill dark text reads on.
    let p = lift(&primary, &surface, 4.5, 0.45);
    let pi = if contrast_ratio(&surface, &p).unwrap_or(0.0) >= 4.5 { surface.clone() } else { "#ffffff".to_string() };
    let mut out = vec![
        ColorToken { slug: "primary".into(), hex: p, usage: "links, buttons and the mark on dark backgrounds".into() },
        ColorToken { slug: "primary-ink".into(), hex: pi, usage: "text on primary in dark mode".into() },
    ];
    if let Some(s2) = get("secondary") {
        out.push(ColorToken { slug: "secondary".into(), hex: lift(&s2, &surface, 3.2, 0.45), usage: "secondary colour in dark mode".into() });
    }
    if let Some(a) = get("accent") {
        out.push(ColorToken { slug: "accent".into(), hex: lift(&a, &surface, 4.5, 0.55), usage: "highlight fills in dark mode; dark text reads on it".into() });
    }
    out.extend([
        ColorToken { slug: "ink".into(), hex: ink, usage: "headings and body text in dark mode".into() },
        ColorToken { slug: "ink-soft".into(), hex: soft, usage: "captions and helper text in dark mode".into() },
        ColorToken { slug: "surface".into(), hex: surface, usage: "page background in dark mode".into() },
        ColorToken { slug: "surface-raised".into(), hex: raised, usage: "cards and panels in dark mode".into() },
        ColorToken { slug: "line".into(), hex: line, usage: "borders and dividers in dark mode".into() },
    ]);
    out
}

impl BrandStandards {
    /// A dark-mode colour by slug.
    pub fn dark_color(&self, slug: &str) -> Option<&str> {
        self.dark.iter().find(|c| c.slug == slug).map(|c| c.hex.as_str())
    }

    /// Problems with the dark palette (empty when there is none).
    pub fn dark_findings(&self) -> Vec<String> {
        let mut f = Vec::new();
        if self.dark.is_empty() {
            return f;
        }
        let pairs = [("ink", "surface", 4.5, "body text"), ("ink-soft", "surface", 4.5, "captions"), ("primary", "surface", 3.0, "links and icons"), ("primary-ink", "primary", 4.5, "button text")];
        for (fg, bg, need, what) in pairs {
            if let (Some(a), Some(b)) = (self.dark_color(fg), self.dark_color(bg)) {
                if let Some(r) = contrast_ratio(a, b) {
                    if r < need {
                        f.push(format!("dark mode {fg} on {bg} is {r:.2}:1; {what} needs {need}:1"));
                    }
                }
            }
        }
        f
    }

    /// `@media (prefers-color-scheme: dark)` overrides for the dark palette.
    pub fn dark_css(&self) -> String {
        if self.dark.is_empty() {
            return String::new();
        }
        let vars: String = self.dark.iter().map(|c| format!("--color-{}:{};", c.slug, c.hex)).collect();
        format!("@media (prefers-color-scheme:dark){{:root{{{vars}color-scheme:dark}}}}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_dark_palettes_read_well() {
        for primary in ["#c2502a", "#1f6f8b", "#8d7249", "#e9c46a", "#264653", "#6b2fbe"] {
            let mut b = BrandStandards::default();
            b.colors.iter_mut().find(|c| c.slug == "primary").unwrap().hex = primary.into();
            b.colors.push(ColorToken { slug: "accent".into(), hex: "#f2b33d".into(), usage: String::new() });
            b.dark = derive_dark(&b);
            assert!(b.dark_findings().is_empty(), "{primary}: {:?}", b.dark_findings());
            let s = b.dark_color("surface").unwrap();
            assert!(hsl(s).unwrap().2 < 0.15, "dark ground");
            assert!(contrast_ratio(b.dark_color("surface").unwrap(), b.dark_color("accent").unwrap()).unwrap() >= 4.5, "dark text on the accent");
            // Hue kept.
            let (h1, _, _) = hsl(primary).unwrap();
            let (h2, _, _) = hsl(b.dark_color("primary").unwrap()).unwrap();
            let gap = (h1 - h2).rem_euclid(360.0).min((h2 - h1).rem_euclid(360.0));
            assert!(gap < 12.0, "{primary}: hue {h1} → {h2}");
        }
        let b = BrandStandards { dark: vec![], ..Default::default() };
        assert_eq!(b.dark_css(), "");
    }
}

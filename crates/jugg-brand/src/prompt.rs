//! Image-generation prompts built from the brand, one brief per kind of image,
//! and the default imagery and voice wording shared with the brand book (so
//! what the book promises is what the image model is told).

use crate::{BrandStandards, ImageryRules, Voice};
use serde::{Deserialize, Serialize};

/// Defaults for brands that haven't written their own rules yet. The brand
/// book prints these and the image prompts use them: one source of truth.
pub mod defaults {
    pub const IMAGERY_STYLE: [&str; 4] = [
        "natural, directional daylight",
        "real people, places and products doing real things",
        "honest, true-to-life colour with a gentle grade toward the brand palette",
        "uncluttered frames with one clear subject",
    ];
    pub const IMAGERY_AVOID: [&str; 5] = [
        "generic stock poses (handshakes, headsets, pointing at screens)",
        "heavy filters, HDR and over-saturated colour",
        "busy, cluttered backgrounds",
        "text, watermarks or logos baked into the image",
        "glossy 3D renders and purple-blue tech gradients",
    ];
    pub const ICON_STYLE: &str = "simple line pictograms on a 24-unit grid: even 2-unit rounded strokes, rounded corners and joins, one idea per icon, flat colour with at most one small accent fill, no shading";
    pub const TEXTURE_STYLE: &str = "subtle, tactile, low-contrast natural surfaces (paper grain, linen, plaster, stone) that sit quietly behind text";
    pub const VOICE_TRAITS: [&str; 3] = ["clear", "warm", "direct"];
    pub const READING_LEVEL: &str = "grade 8";
    pub const BANNED_PHRASES: [&str; 8] = ["world-class", "best-in-class", "cutting-edge", "game-changing", "synergy", "leverage", "solutions provider", "we are passionate about"];
    pub const LOGO_DONTS: [&str; 5] = [
        "stretch, squash or rotate it",
        "recolour it outside the palette",
        "add shadows, outlines, glows or other effects",
        "place the full-colour version on busy photos or dark colours (use the reversed version)",
        "set it smaller than its minimum size",
    ];
}

fn or_default(v: &[String], d: &[&str]) -> Vec<String> {
    let v: Vec<String> = v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if v.is_empty() {
        d.iter().map(|s| s.to_string()).collect()
    } else {
        v
    }
}

impl ImageryRules {
    /// The brand's imagery style words, or the defaults.
    pub fn style_or_default(&self) -> Vec<String> {
        or_default(&self.style, &defaults::IMAGERY_STYLE)
    }
    pub fn avoid_or_default(&self) -> Vec<String> {
        or_default(&self.avoid, &defaults::IMAGERY_AVOID)
    }
    pub fn icon_style_or_default(&self) -> String {
        let s = self.icon_style.trim();
        if s.is_empty() { defaults::ICON_STYLE.into() } else { s.into() }
    }
    pub fn texture_style_or_default(&self) -> String {
        let s = self.texture_style.trim();
        if s.is_empty() { defaults::TEXTURE_STYLE.into() } else { s.into() }
    }
}

impl Voice {
    pub fn traits_or_default(&self) -> Vec<String> {
        or_default(&self.traits, &defaults::VOICE_TRAITS)
    }
    pub fn reading_level_or_default(&self) -> String {
        let s = self.reading_level.trim();
        if s.is_empty() { defaults::READING_LEVEL.into() } else { s.into() }
    }
    pub fn banned_or_default(&self) -> Vec<String> {
        if self.cleared.iter().any(|c| c == "banned_phrases") {
            return self.banned_phrases.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        }
        or_default(&self.banned_phrases, &defaults::BANNED_PHRASES)
    }
}

/// What kind of image is being made; each gets its own brief.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageKind {
    #[default]
    Photo,
    Illustration,
    /// A recurring character or mascot (kept the same from image to image).
    Character,
    /// Brand graphics: shapes, badges, dividers, abstract motifs.
    Graphic,
    Icon,
    Texture,
    Logo,
}

impl ImageKind {
    /// Tool/asset words → kind ("image" is a photo, "icon_set" an icon).
    pub fn parse(s: &str) -> ImageKind {
        match s.trim().to_ascii_lowercase().as_str() {
            "illustration" | "drawing" => ImageKind::Illustration,
            "character" | "characters" | "mascot" => ImageKind::Character,
            "graphic" | "graphics" | "shape" | "badge" | "motif" => ImageKind::Graphic,
            "icon" | "icon_set" | "icons" => ImageKind::Icon,
            "texture" | "pattern" | "background" => ImageKind::Texture,
            "logo" | "mark" => ImageKind::Logo,
            _ => ImageKind::Photo,
        }
    }

    /// The style-reference category this kind is kept consistent within, if any.
    /// Icons and logos have their own systems (icon style, the logo itself).
    pub fn style_role(self) -> Option<&'static str> {
        match self {
            ImageKind::Photo => Some("photo"),
            ImageKind::Illustration => Some("illustration"),
            ImageKind::Character => Some("character"),
            ImageKind::Graphic => Some("graphic"),
            ImageKind::Texture => Some("texture"),
            ImageKind::Icon | ImageKind::Logo => None,
        }
    }
}

/// Style-reference categories, in the order they're shown.
pub const STYLE_ROLES: [(&str, &str); 5] = [("photo", "Stock photos"), ("illustration", "Illustrations"), ("character", "Characters"), ("graphic", "Graphics"), ("texture", "Textures")];

/// Canvas shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aspect {
    #[default]
    Square,
    Landscape,
    Portrait,
}

impl Aspect {
    pub fn parse(s: &str) -> Aspect {
        match s.trim().to_ascii_lowercase().as_str() {
            "landscape" | "wide" | "3:2" | "16:9" => Aspect::Landscape,
            "portrait" | "tall" | "2:3" | "4:5" => Aspect::Portrait,
            _ => Aspect::Square,
        }
    }
    /// "Landscape 3:2 aspect ratio." (the same sentence the image hand-off uses).
    pub fn sentence(self) -> &'static str {
        match self {
            Aspect::Square => "Square 1:1 aspect ratio.",
            Aspect::Landscape => "Landscape 3:2 aspect ratio.",
            Aspect::Portrait => "Portrait 2:3 aspect ratio.",
        }
    }
}

impl BrandStandards {
    fn hex_or(&self, slug: &str, fallback: &str) -> String {
        self.color(slug).unwrap_or(fallback).to_string()
    }

    fn who(&self) -> String {
        match self.tagline.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => format!("{} ({})", self.name, t.trim_end_matches('.')),
            None => self.name.clone(),
        }
    }

    /// Brand guidance for one kind of image: look, colour, composition,
    /// negative guidance and aspect ratio. The subject goes in front of it
    /// (see [`BrandStandards::image_prompt`]).
    pub fn image_brief(&self, kind: ImageKind, aspect: Aspect) -> String {
        let (ink, surface, primary) = (self.hex_or("ink", "#1b1a17"), self.hex_or("surface", "#faf8f4"), self.hex_or("primary", "#c2502a"));
        let soft = self.hex_or("ink-soft", "#5e5a52");
        let line = self.hex_or("line", "#e7e2d8");
        let style = self.imagery.style_or_default().join(", ");
        let mut avoid = self.imagery.avoid_or_default();
        let no_text = "no text, lettering, captions, watermarks, signatures or logos unless the request asks for them";
        let who = self.who();
        let parts: Vec<String> = match kind {
            ImageKind::Photo => {
                avoid.push("illustration, 3D render or AI-gloss look".into());
                avoid.push("distorted hands or faces".into());
                vec![
                    format!("A realistic photograph for {who}."),
                    format!("Look: {style}."),
                    "Lighting and camera: soft natural light with real shadows, a believable lens (35–85 mm), medium depth of field, sharp focus on the subject, fine natural detail and texture.".into(),
                    format!(
                        "Colour: true-to-life colour. Use the brand palette as grading and accent guidance, not a limit: a gentle grade toward it, and the brand colour {primary} appearing naturally once or twice in the scene (clothing, a prop, light). Don't tint the whole image. Reference palette: ink {ink}, surface {surface}, primary {primary}."
                    ),
                    "Composition: one clear subject with a strong focal point, uncluttered background, calm negative space on one side for a headline; don't crop people at the joints.".into(),
                    format!("Avoid: {}; {no_text}.", avoid.join(", ")),
                ]
            }
            ImageKind::Illustration => vec![
                format!("A flat editorial illustration for {who}."),
                match self.imagery.illustration.trim() {
                    "" => format!("Style: clean vector shapes, consistent line weight, simple geometric forms, considered and modern; mood: {style}."),
                    own => format!("Style: {own}; the brand's own illustration style, kept consistent across every piece."),
                },
                match (self.color("secondary"), self.color("accent")) {
                    (Some(s2), accent) => format!(
                        "Colour: only the brand palette, exactly: surface {surface}, primary {primary}, secondary {s2}{}, ink {ink} and ink-soft {soft} for detail. Balanced about 60/30/10: surface, then primary and secondary, then the rest.",
                        accent.map(|a| format!(", accent {a} as a small highlight")).unwrap_or_default()
                    ),
                    (None, _) => format!("Colour: only the brand palette, exactly: ink {ink}, surface {surface}, primary {primary} as the single accent, ink-soft {soft} and line {line} for secondary shapes. Mostly surface and ink, primary used sparingly."),
                },
                "Composition: one clear idea, generous negative space, balanced weight, no tiny details that disappear when small.".into(),
                format!("Avoid: {}; photo-realism, 3D, heavy gradients, drop shadows; {no_text}.", avoid.join(", ")),
            ],
            ImageKind::Character => vec![
                format!("A character for {who}: a recurring brand character or mascot."),
                match self.imagery.illustration.trim() {
                    "" => format!("Style: clean illustrated character with simple, confident shapes and consistent line weight; friendly, expressive and easy to recognise; mood: {style}."),
                    own => format!("Style: {own}, drawn as a character; the same style every time."),
                },
                format!("Colour: the brand palette: primary {primary} and ink {ink} for the character, surface {surface} or a plain flat background, ink-soft {soft} for detail."),
                "Consistency: the same character must be recognisable across many images: keep face, proportions, outfit, colours and line style identical; only pose, expression and setting change.".into(),
                "Composition: the character as the clear focus, full figure unless asked otherwise, generous space around it, readable small.".into(),
                format!("Avoid: {}; photo-realism, uncanny faces, extra limbs or fingers, {no_text}.", avoid.join(", ")),
            ],
            ImageKind::Graphic => vec![
                format!("A brand graphic for {who}: an abstract shape, badge, divider, sticker or motif, not a scene."),
                format!("Style: flat vector-like shapes with crisp edges, consistent corner radius and stroke; built to sit beside type and photos; mood: {style}."),
                format!("Colour: only the brand palette, exactly: primary {primary}, ink {ink}, surface {surface}{}; solid fills, no gradients.", self.color("secondary").map(|s2| format!(", secondary {s2}")).unwrap_or_default()),
                "Composition: one graphic element centred on a plain flat background with clear space around it, so it can be cut out and reused.".into(),
                format!("Avoid: scenes, people, photographic detail, 3D, shadows, textures; {no_text}."),
            ],
            ImageKind::Icon => vec![
                format!("An icon for {who}."),
                format!("Style: {}.", self.imagery.icon_style_or_default()),
                match self.color("accent").filter(|_| self.color("secondary").is_some()) {
                    Some(a) => format!("Colour: exactly these and nothing else: ink {ink} for the strokes, primary {primary} or accent {a} for at most one small fill, on a plain flat {surface} background (or transparent)."),
                    None => format!("Colour: exactly these and nothing else: ink {ink} for the strokes, primary {primary} for at most one small accent, on a plain flat {surface} background (or transparent)."),
                },
                "Composition: a single centred pictogram on a square canvas with about 12% padding on every side, recognisable at 24 px; it must clearly depict the subject, not a plain circle, square or blob.".into(),
                format!("Avoid: shading, gradients, 3D, drop shadows, outlines around the canvas, photographic detail; {no_text}."),
            ],
            ImageKind::Texture => vec![
                format!("A seamless background texture for {who}."),
                format!("Style: {}.", self.imagery.texture_style_or_default()),
                format!("Colour: built from surface {surface} and line {line}, with fine detail in ink-soft {soft} and at most a faint trace of primary {primary}; low contrast so text stays readable on top."),
                "Composition: even detail across the whole frame, tileable edges, no focal point, no objects, no vignette or lighting falloff.".into(),
                format!("Avoid: busy or high-contrast patterns, recognisable objects, {no_text}."),
            ],
            ImageKind::Logo => vec![
                format!("A logo exploration for {who}."),
                format!(
                    "Style: a simple, memorable mark that works in one colour and at 16 px: flat vector shapes, confident geometry, consistent stroke and corner radius. If lettering is used, spell the name exactly \"{}\" in a clean typeface in the spirit of {}.",
                    self.name, self.typography.heading.family
                ),
                format!("Colour: exactly primary {primary} and ink {ink} on a plain flat {surface} background; nothing else."),
                "Composition: the logo alone, centred, with clear space of at least a quarter of its height on every side; no mockup, scene, paper, wall or device.".into(),
                "Avoid: gradients, shadows, bevels, photographic detail, clip-art, swooshes, globes, lightbulbs and other generic symbols, any text other than the business name.".into(),
            ],
        };
        format!("{} {}", parts.join(" "), aspect.sentence())
    }

    /// The full prompt: the subject first (models weight the start), then the brand brief.
    pub fn image_prompt(&self, kind: ImageKind, aspect: Aspect, subject: &str) -> String {
        format!("Subject: {}. {}", subject.trim().trim_end_matches('.'), self.image_brief(kind, aspect))
    }

    /// Kept for callers that don't say what they're making: the photo brief.
    pub fn image_prompt_preamble(&self) -> String {
        self.image_brief(ImageKind::Photo, Aspect::Square)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brand() -> BrandStandards {
        let mut b = BrandStandards::default();
        b.name = "Northwind Climbing Co".into();
        b.tagline = Some("Bouldering gym and guided outdoor climbs.".into());
        b
    }

    #[test]
    fn photo_brief_is_realistic_and_uses_palette_as_guidance() {
        let b = brand();
        let p = b.image_prompt(ImageKind::Photo, Aspect::Landscape, "golden hour bouldering on coastal granite");
        assert!(p.starts_with("Subject: golden hour bouldering"), "{p}");
        assert!(p.contains("realistic photograph") && p.contains("Northwind Climbing Co (Bouldering gym"));
        assert!(p.contains("not a limit") && !p.contains("use only these"), "palette is grading guidance for photos");
        assert!(p.contains("Lighting") && p.contains("Composition"));
        assert!(p.contains("no text") && p.contains("watermarks") && p.contains("logos unless"));
        assert!(p.ends_with("Landscape 3:2 aspect ratio."));
        assert!(p.contains(defaults::IMAGERY_STYLE[0]), "default style words shared with the brand book");
    }

    #[test]
    fn icon_brief_uses_icon_style_and_exact_palette() {
        let mut b = brand();
        let p = b.image_brief(ImageKind::Icon, Aspect::Square);
        assert!(p.contains(defaults::ICON_STYLE));
        assert!(p.contains("exactly these and nothing else") && p.contains(b.color("primary").unwrap()) && p.contains(b.color("ink").unwrap()));
        assert!(p.contains("not a plain circle"));
        assert!(p.ends_with("Square 1:1 aspect ratio."));
        b.imagery.icon_style = "duotone glyphs with 3 px strokes".into();
        assert!(b.image_brief(ImageKind::Icon, Aspect::Square).contains("duotone glyphs with 3 px strokes"));
    }

    #[test]
    fn character_and_graphic_have_their_own_briefs_and_roles() {
        let b = brand();
        let c = b.image_brief(ImageKind::Character, Aspect::Square);
        assert!(c.contains("recurring brand character") && c.contains("keep face, proportions, outfit"));
        let g = b.image_brief(ImageKind::Graphic, Aspect::Square);
        assert!(g.contains("not a scene") && g.contains("no gradients"));
        assert_eq!(ImageKind::parse("mascot"), ImageKind::Character);
        assert_eq!(ImageKind::parse("graphic"), ImageKind::Graphic);
        assert_eq!(ImageKind::parse("image").style_role(), Some("photo"));
        assert_eq!(ImageKind::Icon.style_role(), None);
        assert!(STYLE_ROLES.iter().all(|(r, _)| ["photo", "illustration", "character", "graphic", "texture"].contains(r)));
    }

    #[test]
    fn texture_illustration_and_logo_briefs_differ() {
        let mut b = brand();
        b.imagery.texture_style = "chalk dust on dark slate".into();
        let t = b.image_brief(ImageKind::Texture, Aspect::Square);
        assert!(t.contains("chalk dust on dark slate") && t.contains("tileable") && t.contains("no focal point"));
        let i = b.image_brief(ImageKind::Illustration, Aspect::Portrait);
        assert!(i.contains("flat editorial illustration") && i.contains("only the brand palette") && i.ends_with("Portrait 2:3 aspect ratio."));
        let l = b.image_brief(ImageKind::Logo, Aspect::Square);
        assert!(l.contains("\"Northwind Climbing Co\"") && l.contains(&b.typography.heading.family) && l.contains("no mockup"));
        let all = [ImageKind::Photo, ImageKind::Illustration, ImageKind::Icon, ImageKind::Texture, ImageKind::Logo].map(|k| b.image_brief(k, Aspect::Square));
        for (i, a) in all.iter().enumerate() {
            for c in &all[i + 1..] {
                assert_ne!(a, c);
            }
        }
        assert_eq!(ImageKind::parse("icon_set"), ImageKind::Icon);
        assert_eq!(ImageKind::parse("image"), ImageKind::Photo);
        assert_eq!(Aspect::parse("landscape"), Aspect::Landscape);
    }

    #[test]
    fn own_rules_replace_defaults() {
        let mut b = brand();
        b.imagery.style = vec!["moody blue hour".into()];
        b.imagery.avoid = vec!["crowds".into()];
        let p = b.image_brief(ImageKind::Photo, Aspect::Square);
        assert!(p.contains("moody blue hour") && p.contains("crowds") && !p.contains(defaults::IMAGERY_STYLE[0]));
    }
}

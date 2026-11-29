//! Block → static HTML. No inline scripts, no inline styles, no external
//! origins: the CSP below is the whole contract.

use crate::{esc, Block, Card, Field, FieldKind, Image, Link, Page, Tone};
use jugg_brand::BrandStandards;

pub struct Csp;

impl Csp {
    /// Public-site policy. Nothing outside the site's own origin, ever.
    /// `connect-src 'self'` only lets same-origin fetches (crawlers' robots.txt
    /// checks) through; the page itself has no scripts.
    pub const PUBLIC: &'static str = "default-src 'none'; img-src 'self' data:; style-src 'self'; font-src 'self'; connect-src 'self'; \
        form-action 'self'; base-uri 'none'; frame-ancestors 'none'; upgrade-insecure-requests";
}

pub const SECURITY_HEADERS: &[(&str, &str)] = &[
    ("strict-transport-security", "max-age=63072000; includeSubDomains; preload"),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    ("permissions-policy", "camera=(), microphone=(), geolocation=(), interest-cohort=()"),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
];

/// Site stylesheet: brand tokens + the fixed component layer (tokens only) +
/// primary-button colours per section tone, chosen so every button stands out.
pub fn site_css(brand: &BrandStandards) -> String {
    let mut css = brand.to_css();
    css.push_str(include_str!("site.css"));
    for t in [Tone::Light, Tone::Dark, Tone::Accent] {
        let (bg, fg) = button_colours(brand, t);
        css.push_str(&format!(".{} .btn-primary{{background:var(--color-{bg});color:var(--color-{fg})}}\n", tone(t)));
    }
    // A brand with a dark palette follows the visitor's light/dark setting.
    css.push_str(&brand.dark_css());
    css
}

/// Colour token behind a section of this tone.
pub fn section_colour(t: Tone) -> &'static str {
    match t {
        Tone::Light => "surface",
        Tone::Dark => "ink",
        Tone::Accent => "primary",
    }
}

fn hex<'a>(brand: &'a BrandStandards, slug: &str) -> &'a str {
    brand.color(slug).unwrap_or(match slug {
        "ink" => "#1b1a17",
        "surface" => "#faf8f4",
        "primary" => "#c2502a",
        _ => "#ffffff",
    })
}

/// Contrast of a primary button against its section (WCAG 1.4.11 wants 3:1)
/// and of its label against the button (4.5:1).
pub fn button_contrast(brand: &BrandStandards, t: Tone) -> (f64, f64) {
    let (bg, fg) = button_colours(brand, t);
    let c = |a: &str, b: &str| jugg_brand::contrast_ratio(hex(brand, a), hex(brand, b)).unwrap_or(1.0);
    (c(bg, section_colour(t)), c(fg, bg))
}

/// (button, label) colour tokens for a primary button in a section of this
/// tone: the brand primary where it stands out, inverted otherwise (a primary
/// button on a primary-coloured section would vanish).
pub fn button_colours(brand: &BrandStandards, t: Tone) -> (&'static str, &'static str) {
    let candidates: &[(&'static str, &'static str)] = match t {
        Tone::Light => &[("primary", "primary-ink"), ("ink", "surface")],
        Tone::Dark => &[("primary", "primary-ink"), ("surface", "ink")],
        Tone::Accent => &[("ink", "surface"), ("surface", "ink")],
    };
    let c = |a: &str, b: &str| jugg_brand::contrast_ratio(hex(brand, a), hex(brand, b)).unwrap_or(1.0);
    let section = section_colour(t);
    candidates
        .iter()
        .copied()
        .find(|(bg, fg)| c(bg, section) >= 3.0 && c(fg, bg) >= 4.5)
        .unwrap_or_else(|| candidates.iter().copied().max_by(|a, b| c(a.0, section).min(c(a.1, a.0) / 1.5).total_cmp(&c(b.0, section).min(c(b.1, b.0) / 1.5))).unwrap_or(candidates[0]))
}

pub fn render_page(page: &Page, brand: &BrandStandards, css_href: &str) -> String {
    crate::site::render_page_with(page, brand, &crate::site::SiteContext { css_href: css_href.into(), ..Default::default() })
}

pub(crate) fn body_html(page: &Page) -> String {
    let mut body = String::new();
    for b in &page.blocks {
        body.push_str(&block(b));
    }
    body
}

#[allow(dead_code)]
fn render_page_legacy(page: &Page, brand: &BrandStandards, css_href: &str) -> String {
    let body = body_html(page);
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{title}</title><meta name=\"description\" content=\"{desc}\">\
         <meta property=\"og:title\" content=\"{title}\"><meta property=\"og:description\" content=\"{desc}\">\
         <link rel=\"stylesheet\" href=\"{css}\"></head>\
         <body><a class=\"skip\" href=\"#main\">Skip to content</a>\
         <header class=\"site-header\"><a class=\"brand\" href=\"/\">{name}</a></header>\
         <main id=\"main\">{body}</main>\
         <footer class=\"site-footer\"><p>© {name}</p></footer></body></html>",
        lang = esc(page.lang.as_deref().unwrap_or("en")),
        title = esc(&page.title),
        desc = esc(&page.description),
        css = esc(css_href),
        name = esc(&brand.name),
    )
}

fn tone(t: Tone) -> &'static str {
    match t {
        Tone::Light => "tone-light",
        Tone::Dark => "tone-dark",
        Tone::Accent => "tone-accent",
    }
}

fn eyebrow(e: &Option<String>) -> String {
    e.as_ref().map(|e| format!("<p class=\"eyebrow\">{}</p>", esc(e))).unwrap_or_default()
}

fn link(l: &Link, class: &str) -> String {
    format!("<a class=\"{class}\" href=\"{}\">{}</a>", esc(&l.href), esc(&l.label))
}

fn img(i: &Image, eager: bool) -> String {
    format!(
        "<img src=\"{}\" alt=\"{}\" width=\"{}\" height=\"{}\" decoding=\"async\" loading=\"{}\"{}>",
        esc(&i.src),
        esc(&i.alt),
        i.width,
        i.height,
        if eager { "eager" } else { "lazy" },
        if eager { " fetchpriority=\"high\"" } else { "" }
    )
}

fn paragraphs(s: &str) -> String {
    s.split("\n\n").filter(|p| !p.trim().is_empty()).map(|p| format!("<p>{}</p>", esc(p.trim()))).collect()
}

fn card(c: &Card) -> String {
    format!(
        "<article class=\"card\">{}<h3>{}</h3>{}{}</article>",
        c.image.as_ref().map(|i| img(i, false)).unwrap_or_default(),
        esc(&c.heading),
        paragraphs(&c.body),
        c.link.as_ref().map(|l| link(l, "card-link")).unwrap_or_default()
    )
}

fn field(f: &Field) -> String {
    let req = if f.required { " required" } else { "" };
    let id = format!("f-{}", esc(&f.name));
    let input = match f.kind {
        FieldKind::Textarea => format!("<textarea id=\"{id}\" name=\"{}\" rows=\"5\"{req}></textarea>", esc(&f.name)),
        k => {
            let ty = match k {
                FieldKind::Email => "email",
                FieldKind::Tel => "tel",
                _ => "text",
            };
            format!("<input id=\"{id}\" name=\"{}\" type=\"{ty}\"{req}>", esc(&f.name))
        }
    };
    format!("<div class=\"field\"><label for=\"{id}\">{}</label>{input}</div>", esc(&f.label))
}

fn block(b: &Block) -> String {
    match b {
        Block::Hero { eyebrow: e, heading, body, cta, secondary, image, tone: t } => format!(
            "<section class=\"block hero {}\"><div class=\"inner\">{}<h1>{}</h1>{}<div class=\"actions\">{}{}</div></div>{}</section>",
            tone(*t),
            eyebrow(e),
            esc(heading),
            body.as_deref().map(paragraphs).unwrap_or_default(),
            cta.as_ref().map(|l| link(l, "btn btn-primary")).unwrap_or_default(),
            secondary.as_ref().map(|l| link(l, "btn btn-ghost")).unwrap_or_default(),
            image.as_ref().map(|i| format!("<figure class=\"hero-media\">{}</figure>", img(i, true))).unwrap_or_default(),
        ),
        Block::Section { eyebrow: e, heading, body, tone: t } => {
            format!("<section class=\"block section {}\"><div class=\"inner\">{}<h2>{}</h2>{}</div></section>", tone(*t), eyebrow(e), esc(heading), paragraphs(body))
        }
        Block::Cards { eyebrow: e, heading, cards, tone: t } => format!(
            "<section class=\"block cards {}\"><div class=\"inner\">{}<h2>{}</h2><div class=\"grid\">{}</div></div></section>",
            tone(*t),
            eyebrow(e),
            esc(heading),
            cards.iter().map(card).collect::<String>()
        ),
        Block::Gallery { heading, images, tone: t } => format!(
            "<section class=\"block gallery {}\"><div class=\"inner\">{}<div class=\"grid\">{}</div></div></section>",
            tone(*t),
            heading.as_ref().map(|h| format!("<h2>{}</h2>", esc(h))).unwrap_or_default(),
            images.iter().map(|i| format!("<figure>{}</figure>", img(i, false))).collect::<String>()
        ),
        Block::Cta { heading, body, cta, tone: t } => format!(
            "<section class=\"block cta {}\"><div class=\"inner\"><h2>{}</h2>{}{}</div></section>",
            tone(*t),
            esc(heading),
            body.as_deref().map(paragraphs).unwrap_or_default(),
            link(cta, "btn btn-primary")
        ),
        Block::Contact { heading, form, tone: t } => format!(
            "<section class=\"block contact {}\"><div class=\"inner\"><h2>{}</h2>\
             <form method=\"post\" action=\"/forms/{}\">{}<div class=\"hp\" aria-hidden=\"true\"><label>Leave empty<input name=\"_hp\" tabindex=\"-1\" autocomplete=\"off\"></label></div>\
             <button class=\"btn btn-primary\" type=\"submit\">{}</button></form></div></section>",
            tone(*t),
            esc(heading),
            esc(&form.name),
            form.fields.iter().map(field).collect::<String>(),
            esc(&form.submit_label)
        ),
        Block::RawHtml { html, tone: t } => format!("<section class=\"block raw {}\"><div class=\"inner\">{}</div></section>", tone(*t), sanitize(html)),
    }
}

/// Allow-list sanitizer for owner-approved raw HTML (html5ever-based ammonia):
/// only content tags survive, no scripts, styles, frames, forms or event
/// handlers; links limited to https/mailto/tel and site-relative URLs.
fn sanitize(html: &str) -> String {
    use std::collections::HashSet;
    let tags: HashSet<&str> = ["p", "br", "h2", "h3", "h4", "ul", "ol", "li", "strong", "em", "b", "i", "a", "blockquote", "figure", "figcaption", "img", "table", "thead", "tbody", "tr", "th", "td", "span", "div", "hr", "small", "code", "pre"].into_iter().collect();
    let schemes: HashSet<&str> = ["https", "mailto", "tel"].into_iter().collect();
    ammonia::Builder::default()
        .tags(tags)
        .generic_attributes(HashSet::new())
        .tag_attributes([("a", ["href", "title"].into_iter().collect()), ("img", ["src", "alt", "width", "height"].into_iter().collect()), ("td", ["colspan", "rowspan"].into_iter().collect()), ("th", ["colspan", "rowspan", "scope"].into_iter().collect())].into_iter().collect())
        .url_schemes(schemes)
        .url_relative(ammonia::UrlRelative::PassThrough)
        .link_rel(Some("noopener noreferrer"))
        .clean(html)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `<` in sanitized output starts a real tag (text `<` is escaped), so
    /// checking tag bodies is enough to prove no script, handler or bad URL survived.
    fn tags_are_safe(out: &str) -> Result<(), String> {
        for tag in out.split('<').skip(1).map(|t| t.split('>').next().unwrap_or("").to_ascii_lowercase()) {
            let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace()).next().unwrap_or("");
            if ["script", "iframe", "object", "embed", "style", "svg", "math", "form", "input", "base", "meta", "link"].contains(&name) {
                return Err(format!("tag <{tag}>"));
            }
            for attr in tag.split_whitespace().skip(1) {
                let key = attr.split('=').next().unwrap_or("");
                if key.starts_with("on") || key == "style" || key == "srcdoc" || key == "formaction" {
                    return Err(format!("attribute {attr} in <{tag}>"));
                }
            }
            let squashed: String = tag.chars().filter(|c| !c.is_whitespace()).collect();
            for bad in ["=\"javascript:", "=\"vbscript:", "=\"data:", "=javascript:", "=data:"] {
                if squashed.contains(bad) {
                    return Err(format!("url {bad} in <{tag}>"));
                }
            }
        }
        Ok(())
    }

    const HOSTILE: &[&str] = &[
        "<script>alert(1)</script>", "<SCRIPT SRC=//x.js>", "<img src=x onerror=alert(1)>", "<a href=\"javascript:alert(1)\">x</a>",
        "<a href=\" jaVa&#115;cript:alert(1)\">x</a>", "<a href=\"data:text/html,<script>\">x</a>", "<svg onload=alert(1)>", "<iframe srcdoc=\"<b>\">",
        "<p style=\"background:url(javascript:x)\">", "<math><mi xlink:href=\"javascript:x\">", "<form action=x><input>", "<base href=//evil>",
        "<!--", "-->", "<![CDATA[", "]]>", "\"", "'", "<", ">", "&", "<p>", "</p>", "<a href=\"https://ok.example\">ok</a>", "<details open ontoggle=x>",
        "<img src=\"https://ok/x.png\" alt=\"a\">", "<table><tr><td colspan=2 onclick=x>", "<noscript><p title=\"</noscript><img src=x onerror=x>\">",
        "<a href=\"vbscript:x\">", "<object data=x>", "<meta http-equiv=refresh content=0;url=x>", "<style>@import x</style>", "<b>", "</b>",
    ];

    fn hostile_html() -> impl proptest::strategy::Strategy<Value = String> {
        use proptest::prelude::*;
        proptest::collection::vec(prop_oneof![proptest::sample::select(HOSTILE).prop_map(String::from), "[a-z ]{0,8}"], 0..24).prop_map(|v| v.concat())
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(512))]
        #[test]
        fn sanitizer_output_is_always_safe(html in hostile_html()) {
            let out = sanitize(&html);
            if let Err(e) = tags_are_safe(&out) {
                proptest::prop_assert!(false, "{e}\ninput: {html}\noutput: {out}");
            }
        }
    }

    #[test]
    fn renders_escaped_and_scriptless() {
        let page = Page {
            slug: "/".into(),
            title: "<Acme>".into(),
            description: "d".into(),
            lang: None,
            nav: None,
            blocks: vec![
                Block::Hero { eyebrow: None, heading: "Hi \"there\"".into(), body: None, cta: None, secondary: None, image: None, tone: Tone::Dark },
                Block::RawHtml { html: "<p onclick=\"x()\">ok</p><script>alert(1)</script><a href=\"javascript:alert(1)\">x</a>".into(), tone: Tone::Light },
            ],
        };
        let html = render_page(&page, &BrandStandards::default(), "/site.css");
        assert!(html.contains("&lt;Acme&gt;"));
        assert!(html.contains("Hi &quot;there&quot;"));
        assert!(!html.to_lowercase().contains("<script"));
        assert!(!html.contains("onclick"));
        assert!(!html.contains("javascript:"));
        // Classic bypasses an ad-hoc stripper misses.
        for evil in [
            "<img src=x onerror=alert(1)>",
            "<svg><script>alert(1)</script></svg>",
            "<a href=\"jav&#x09;ascript:alert(1)\">x</a>",
            "<scr<script>ipt>alert(1)</script>",
            "<iframe src=\"https://evil\"></iframe>",
            "<div style=\"background:url(javascript:alert(1))\">x</div>",
            "<form action=https://evil><input name=p></form>",
            "<a href=\"data:text/html,<script>alert(1)</script>\">x</a>",
        ] {
            let out = sanitize(evil).to_lowercase();
            assert!(!out.contains("<script") && !out.contains("onerror") && !out.contains("javascript") && !out.contains("<iframe") && !out.contains("style=") && !out.contains("<form") && !out.contains("data:"), "{evil} -> {out}");
        }
        let css = site_css(&BrandStandards::default());
        assert!(jugg_brand::lint_css(&BrandStandards::default(), &css).is_empty(), "site.css must pass its own brand gate");
    }
}

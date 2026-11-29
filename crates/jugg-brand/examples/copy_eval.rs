//! Blind comparison of copy-editing arms (FINAL-PASS-HANDOFF.md, "Copy review").
//!
//! prepare: run the arms on a synthetic fixture set and write a blinded rating sheet.
//!   cargo run -p jugg-brand --example copy_eval -- prepare fixtures.json OUT_DIR [--seed N] [--arm NAME=outputs.json]...
//!   Built-in arms: `unchanged` (the draft as is) and `final_pass` (Juggernaught's
//!   deterministic pass, every edit accepted). Other arms, such as a fixed Humanize
//!   version or the AI rewrite, are added from files mapping fixture id to output text.
//!   Writes OUT_DIR/sheet.csv (for raters: no arm names, randomized order),
//!   OUT_DIR/key.csv (label → arm, automatic fact checks), OUT_DIR/summary.md.
//!
//! score: merge the key with one or more filled-in sheets.
//!   cargo run -p jugg-brand --example copy_eval -- score OUT_DIR/key.csv rater1.csv [rater2.csv ...]
//!   Reports per-arm means and every item where raters disagree by 2 or more.
//!
//! Fidelity is judged first and automatically: each fixture lists facts that must
//! survive verbatim, and the pass's own locked-fact extractor is run as well. Rater
//! columns: voice_fit (1-5), readability (1-5), wording_ok (y/n), edit_effort
//! (0 none … 3 rewrite), notes. Provider names and detector scores never appear in
//! the sheet.

use jugg_brand::copy::{missing_locked, review_field};
use jugg_brand::readability::reading_grade;
use jugg_brand::Voice;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const VERSION: &str = "copy_eval 1";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("prepare") => prepare(&args[1..]),
        Some("score") => score(&args[1..]),
        _ => Err("usage: copy_eval prepare FIXTURES OUT_DIR [--seed N] [--arm NAME=FILE]... | copy_eval score KEY SHEET...".into()),
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(2);
    }
}

struct Fixture {
    id: String,
    format: String,
    text: String,
    must_keep: Vec<String>,
    voice: Voice,
}

fn fixtures(path: &Path) -> Result<Vec<Fixture>, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("fixtures aren't JSON: {e}"))?;
    let list = v.as_array().ok_or("fixtures must be a JSON array")?;
    let strs = |x: &Value| x.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default();
    list.iter()
        .map(|f| {
            let text = f["text"].as_str().ok_or("a fixture has no text")?.to_string();
            let must_keep: Vec<String> = strs(&f["must_keep"]);
            if let Some(m) = must_keep.iter().find(|m| !text.contains(m.as_str())) {
                return Err(format!("fixture {}: must_keep “{m}” isn't in its text", f["id"]));
            }
            let mut voice = Voice { traits: strs(&f["voice"]["traits"]), reading_level: f["voice"]["reading_level"].as_str().unwrap_or_default().into(), banned_phrases: strs(&f["voice"]["banned"]), ..Default::default() };
            if voice.banned_phrases.is_empty() {
                voice.cleared = vec!["banned_phrases".into()];
            }
            Ok(Fixture { id: f["id"].as_str().unwrap_or_default().into(), format: f["format"].as_str().unwrap_or("other").into(), text, must_keep, voice })
        })
        .collect()
}

/// Deterministic shuffle (xorshift), so a sheet can be regenerated exactly.
fn shuffle<T>(v: &mut [T], seed: &mut u64) {
    for i in (1..v.len()).rev() {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        v.swap(i, (*seed % (i as u64 + 1)) as usize);
    }
}

fn csv(fields: &[String]) -> String {
    fields.iter().map(|f| if f.contains([',', '"', '\n']) { format!("\"{}\"", f.replace('"', "\"\"")) } else { f.clone() }).collect::<Vec<_>>().join(",") + "\n"
}

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => row.push(std::mem::take(&mut cell)),
            ('\n', false) => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            ('\r', false) => {}
            (c, _) => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// What can be checked without a rater: lost facts, banned words, reading grade.
fn auto_checks(f: &Fixture, out: &str) -> (Vec<String>, Vec<String>, Option<f32>) {
    let mut lost: Vec<String> = f.must_keep.iter().filter(|m| !out.contains(m.as_str())).cloned().collect();
    for l in missing_locked(&f.text, out, &[]) {
        if !lost.contains(&l) {
            lost.push(l);
        }
    }
    let low = out.to_lowercase();
    let banned = f.voice.banned_or_default().into_iter().filter(|b| !b.is_empty() && low.contains(&b.to_lowercase())).collect();
    (lost, banned, reading_grade(out))
}

fn prepare(args: &[String]) -> Result<(), String> {
    let (fx, out) = match args {
        [f, o, ..] => (PathBuf::from(f), PathBuf::from(o)),
        _ => return Err("prepare needs FIXTURES and OUT_DIR".into()),
    };
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut extra: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--seed" => {
                seed = args.get(i + 1).and_then(|s| s.parse().ok()).ok_or("--seed needs a number")?;
                i += 2;
            }
            "--arm" => {
                let (name, file) = args.get(i + 1).and_then(|a| a.split_once('=')).ok_or("--arm needs NAME=FILE")?;
                let v: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?).map_err(|e| format!("{file}: {e}"))?;
                extra.push((name.to_string(), v));
                i += 2;
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    seed = seed.max(1);
    let start_seed = seed;
    let fixtures = fixtures(&fx)?;
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut sheet = csv(&["item", "label", "format", "text", "voice_fit", "readability", "wording_ok", "edit_effort", "notes"].map(String::from));
    let mut key = csv(&["item", "label", "arm", "lost_facts", "banned_words", "grade", "unchanged"].map(String::from));
    let mut totals: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
    let mut items: Vec<&Fixture> = fixtures.iter().collect();
    shuffle(&mut items, &mut seed);
    for f in items {
        let fp = review_field("text", &f.text, &f.voice, &[]).map(|s| s.after).unwrap_or_else(|| f.text.clone());
        let mut arms: Vec<(String, String)> = vec![("unchanged".into(), f.text.clone()), ("final_pass".into(), fp)];
        for (name, outputs) in &extra {
            if let Some(o) = outputs.get(&f.id) {
                arms.push((name.clone(), o.clone()));
            }
        }
        shuffle(&mut arms, &mut seed);
        for (n, (arm, text)) in arms.iter().enumerate() {
            let label = ((b'A' + n as u8) as char).to_string();
            let (lost, banned, grade) = auto_checks(f, text);
            let same = text == &f.text;
            sheet.push_str(&csv(&[f.id.clone(), label.clone(), f.format.clone(), text.clone(), String::new(), String::new(), String::new(), String::new(), String::new()]));
            key.push_str(&csv(&[f.id.clone(), label, arm.clone(), lost.join(" | "), banned.join(" | "), grade.map(|g| format!("{g:.1}")).unwrap_or_default(), same.to_string()]));
            let t = totals.entry(arm.clone()).or_default();
            t.0 += 1;
            t.1 += usize::from(!lost.is_empty());
            t.2 += usize::from(!banned.is_empty());
            t.3 += usize::from(same && f.format == "control");
        }
    }
    let controls = fixtures.iter().filter(|f| f.format == "control").count();
    let mut summary = format!("# Copy pass comparison ({VERSION})\n\n{} fixtures ({controls} plain controls). Seed {start_seed}.\n\nFidelity is checked first; a lost fact disqualifies an output whatever its ratings.\n\n| Arm | Outputs | Lost a fact | Kept a banned word | Controls left unchanged |\n|---|---|---|---|---|\n", fixtures.len());
    for (arm, (n, lost, banned, ctrl)) in &totals {
        let _ = writeln!(summary, "| {arm} | {n} | {lost} | {banned} | {ctrl}/{controls} |");
    }
    summary.push_str("\nRaters get sheet.csv only (no arm names, order randomized). Keep key.csv away from them until scoring.\n");
    for (name, body) in [("sheet.csv", sheet), ("key.csv", key), ("summary.md", summary.clone())] {
        std::fs::write(out.join(name), body).map_err(|e| e.to_string())?;
    }
    print!("{summary}");
    Ok(())
}

fn score(args: &[String]) -> Result<(), String> {
    let (key, sheets) = args.split_first().ok_or("score needs KEY and at least one rated SHEET")?;
    if sheets.is_empty() {
        return Err("score needs at least one rated sheet".into());
    }
    let key_rows = parse_csv(&std::fs::read_to_string(key).map_err(|e| e.to_string())?);
    let mut arm_of: BTreeMap<(String, String), (String, bool)> = BTreeMap::new();
    for r in key_rows.iter().skip(1).filter(|r| r.len() >= 4) {
        arm_of.insert((r[0].clone(), r[1].clone()), (r[2].clone(), !r[3].is_empty()));
    }
    // (item,label) → per-rater (voice_fit, readability, effort)
    let mut ratings: BTreeMap<(String, String), Vec<(f32, f32, f32)>> = BTreeMap::new();
    for s in sheets {
        for r in parse_csv(&std::fs::read_to_string(s).map_err(|e| format!("{s}: {e}"))?).iter().skip(1).filter(|r| r.len() >= 8) {
            let n = |i: usize| r[i].trim().parse::<f32>().ok();
            if let (Some(v), Some(rd), Some(e)) = (n(4), n(5), n(7)) {
                ratings.entry((r[0].clone(), r[1].clone())).or_default().push((v, rd, e));
            }
        }
    }
    let mut per_arm: BTreeMap<String, (f32, f32, f32, usize, usize)> = BTreeMap::new();
    let mut disagreements = Vec::new();
    for (k, rs) in &ratings {
        let Some((arm, lost)) = arm_of.get(k) else { continue };
        let a = per_arm.entry(arm.clone()).or_default();
        if *lost {
            a.4 += 1;
            continue;
        }
        for (v, rd, e) in rs {
            a.0 += v;
            a.1 += rd;
            a.2 += e;
            a.3 += 1;
        }
        let spread = |f: fn(&(f32, f32, f32)) -> f32| rs.iter().map(f).fold(f32::MIN, f32::max) - rs.iter().map(f).fold(f32::MAX, f32::min);
        if rs.len() > 1 && (spread(|r| r.0) >= 2.0 || spread(|r| r.1) >= 2.0) {
            disagreements.push(format!("{} {} ({arm})", k.0, k.1));
        }
    }
    println!("# Scores ({VERSION}, {} rater sheet(s))\n\n| Arm | Voice fit | Readability | Edit effort (lower is better) | Ratings | Excluded for lost facts |\n|---|---|---|---|---|---|", sheets.len());
    for (arm, (v, rd, e, n, lost)) in &per_arm {
        let m = |x: f32| if *n == 0 { "–".to_string() } else { format!("{:.2}", x / *n as f32) };
        println!("| {arm} | {} | {} | {} | {n} | {lost} |", m(*v), m(*rd), m(*e));
    }
    println!("\nRaters disagree by 2+ on: {}", if disagreements.is_empty() { "none".to_string() } else { disagreements.join(", ") });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn csv_round_trips_quotes_commas_and_newlines() {
        let row = vec!["a".to_string(), "b, \"c\"\nd".to_string()];
        assert_eq!(super::parse_csv(&super::csv(&row)), vec![row]);
    }
}

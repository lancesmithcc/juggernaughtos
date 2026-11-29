//! Plain-text readability: sentence splitting and a Flesch-Kincaid grade estimate
//! (heuristic syllables). First draft by the local Inkling worker, reviewed here.

pub fn sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut idx = 0usize;

    while idx < chars.len() {
        let ch = chars[idx];
        match ch {
            '.' | '!' | '?' => {
                let decimal = ch == '.'
                    && idx > 0
                    && idx + 1 < chars.len()
                    && chars[idx - 1].is_ascii_digit()
                    && chars[idx + 1].is_ascii_digit();
                let abbreviation = ch == '.' && is_abbreviation_before(&cur);

                if !decimal && !abbreviation {
                    cur.push(ch);
                    let s = cur.trim().to_string();
                    if !s.is_empty() {
                        out.push(s);
                    }
                    cur.clear();
                } else {
                    cur.push(ch);
                }
            }
            '\n' | '\r' => {
                let s = cur.trim().to_string();
                if !s.is_empty() {
                    out.push(s);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
        idx += 1;
    }

    let s = cur.trim().to_string();
    if !s.is_empty() {
        out.push(s);
    }
    out
}

pub fn reading_grade(text: &str) -> Option<f32> {
    let sents = sentences(text);
    if sents.is_empty() {
        return None;
    }

    let (words, syllables) = count_words_and_syllables(text);
    if words < 3 {
        return None;
    }

    let grade = 0.39 * (words as f32 / sents.len() as f32)
        + 11.8 * (syllables as f32 / words as f32)
        - 15.59;
    Some(grade)
}

fn is_abbreviation_before(cur: &str) -> bool {
    let lower = cur.to_ascii_lowercase();
    for ab in ["e.g", "i.e", "a.m", "p.m", "u.s", "u.k"] {
        if lower.ends_with(ab) {
            return true;
        }
    }

    let token: String = cur
        .chars()
        .rev()
        .take_while(|c| c.is_alphabetic())
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect();
    let token = token.to_ascii_lowercase();
    matches!(
        token.as_str(),
        "mr" | "mrs" | "ms" | "dr" | "st" | "jr" | "sr" | "vs" | "etc"
            | "prof" | "rev" | "gen" | "col" | "capt" | "lt" | "sgt"
            | "approx" | "est"
    )
}

fn count_words_and_syllables(text: &str) -> (usize, usize) {
    let mut words = 0usize;
    let mut syllables = 0usize;
    let mut cur = String::new();

    let flush = |cur: &mut String, words: &mut usize, syllables: &mut usize| {
        if !cur.is_empty() {
            *words += 1;
            *syllables += syllable_count(cur);
            cur.clear();
        }
    };

    for ch in text.chars() {
        if ch.is_alphabetic() {
            cur.push(ch);
        } else {
            flush(&mut cur, &mut words, &mut syllables);
        }
    }
    flush(&mut cur, &mut words, &mut syllables);

    (words, syllables)
}

fn syllable_count(word: &str) -> usize {
    let lower = word.to_lowercase();
    let mut groups = 0usize;
    let mut prev_vowel = false;

    for ch in lower.chars() {
        let vowel = matches!(ch, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
        if vowel && !prev_vowel {
            groups += 1;
        }
        prev_vowel = vowel;
    }

    if groups > 1 && lower.ends_with('e') && !lower.ends_with("le") {
        groups -= 1;
    }

    groups.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_sentence_grade_low() {
        let grade = reading_grade("The cat sat on the mat.").unwrap();
        assert!(grade < 3.0);
    }

    #[test]
    fn long_sentence_grade_high() {
        let grade = reading_grade(
            "Antidisestablishmentarianism is a remarkable intellectual endeavor requiring extraordinary contemplation.",
        )
        .unwrap();
        assert!(grade > 12.0);
    }

    #[test]
    fn decimals_do_not_split() {
        let parts = sentences("Loaves from $4.50 today. Open at 7!");
        assert_eq!(
            parts,
            vec![
                "Loaves from $4.50 today.".to_string(),
                "Open at 7!".to_string()
            ]
        );
    }
}

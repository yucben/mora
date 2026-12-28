//! Deep Module: Speech-Aware 4-Tier Dictation Diff Engine, Weak-Form Extractor & Cloze Builder.
//!
//! Preserves all validated speech-aware dictation rules:
//! - Tier 0 (0 penalty): case/punct/hyphen, numbers & %, U.S./D.C., UK/US spelling,
//!   bidirectional contractions, proper-noun phonetic near-match, symmetric single-copy stutter cleanup.
//! - Tier 1 (Amber): inflection miss (-s/-es/-ed/-ing) or homophone confusion.
//! - Tier 2 (Orange): omitted unstressed weak-form function word -> feeds Stage 3 notes.
//! - Tier 3 (Red): true content-word omission/substitution or extra word.

use crate::model::{DiffIssue, DiffTier, GradeReport};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

mod normalization;
pub(crate) use normalization::spoken_contractions;
use normalization::{normalize, SpokenWords};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClozeMaskMode {
    WeakForms,
    LongContent,
    Both,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClozeToken {
    pub display: String,
    pub answer: String,
    pub masked: bool,
    pub is_weak_form: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClozePrompt {
    pub prompt_text: String,
    pub tokens: Vec<ClozeToken>,
    pub masked_count: usize,
}

pub fn expand_contraction(tok: &str) -> Option<&'static [&'static str]> {
    if tok.contains(['’', '‘', 'ʼ', '＇']) {
        return expand_contraction(&tok.replace(['’', '‘', 'ʼ', '＇'], "'"));
    }
    Some(match tok {
        "i'm" => &["i", "am"],
        "you're" => &["you", "are"],
        "we're" => &["we", "are"],
        "they're" => &["they", "are"],
        "he's" => &["he", "is"],
        "she's" => &["she", "is"],
        "it's" => &["it", "is"],
        "that's" => &["that", "is"],
        "there's" => &["there", "is"],
        "here's" => &["here", "is"],
        "what's" => &["what", "is"],
        "who's" => &["who", "is"],
        "i've" => &["i", "have"],
        "you've" => &["you", "have"],
        "we've" => &["we", "have"],
        "they've" => &["they", "have"],
        "could've" => &["could", "have"],
        "should've" => &["should", "have"],
        "would've" => &["would", "have"],
        "might've" => &["might", "have"],
        "must've" => &["must", "have"],
        "i'd" => &["i", "would"],
        "you'd" => &["you", "would"],
        "he'd" => &["he", "would"],
        "she'd" => &["she", "would"],
        "we'd" => &["we", "would"],
        "they'd" => &["they", "would"],
        "it'd" => &["it", "would"],
        "there'd" => &["there", "would"],
        "that'd" => &["that", "would"],
        "i'll" => &["i", "will"],
        "he'll" => &["he", "will"],
        "she'll" => &["she", "will"],
        "it'll" => &["it", "will"],
        "there'll" => &["there", "will"],
        "that'll" => &["that", "will"],
        "let's" => &["let", "us"],
        "you'll" => &["you", "will"],
        "we'll" => &["we", "will"],
        "they'll" => &["they", "will"],
        "isn't" => &["is", "not"],
        "aren't" => &["are", "not"],
        "wasn't" => &["was", "not"],
        "weren't" => &["were", "not"],
        "don't" => &["do", "not"],
        "doesn't" => &["does", "not"],
        "didn't" => &["did", "not"],
        "haven't" => &["have", "not"],
        "hasn't" => &["has", "not"],
        "hadn't" => &["had", "not"],
        "won't" => &["will", "not"],
        "wouldn't" => &["would", "not"],
        "can't" => &["can", "not"],
        "couldn't" => &["could", "not"],
        "shouldn't" => &["should", "not"],
        "mustn't" => &["must", "not"],
        "needn't" => &["need", "not"],
        "mightn't" => &["might", "not"],
        "gonna" => &["going", "to"],
        "wanna" => &["want", "to"],
        "kinda" => &["kind", "of"],
        "sorta" => &["sort", "of"],
        "gotta" => &["got", "to"],
        _ => return None,
    })
}

fn normalize_uk_us(tok: &str) -> &str {
    match tok {
        "demoralising" => "demoralizing",
        "organisation" => "organization",
        "behaviour" => "behavior",
        "colour" => "color",
        "favour" => "favor",
        "centre" => "center",
        "travelling" => "traveling",
        "marvelling" => "marveling",
        "programme" => "program",
        "realise" => "realize",
        _ => tok,
    }
}

pub fn is_weak_function_word(w: &str) -> bool {
    matches!(
        w,
        "a" | "an" | "the" | "of" | "to" | "in" | "on" | "for" | "at" | "by" | "from" | "with"
            | "as" | "and" | "or" | "but" | "that" | "if" | "so" | "is" | "are" | "was" | "were"
            | "be" | "been" | "have" | "has" | "had" | "do" | "does" | "did" | "her" | "his"
            | "their" | "your" | "our" | "my" | "it" | "he" | "she" | "we" | "they" | "you"
            | "is/has" | "had/would"
    )
}

pub(crate) fn is_function_or_grammar_word(w: &str) -> bool {
    is_weak_function_word(w)
        || expand_contraction(w).is_some()
        || matches!(
            w,
            "i" | "me" | "him" | "us" | "them" | "this" | "these" | "those" | "there" | "here"
                | "what" | "which" | "who" | "whom" | "when" | "where" | "how" | "not" | "no"
                | "can" | "could" | "will" | "would" | "should" | "may" | "might" | "must"
                | "about" | "into" | "out" | "up" | "down" | "over" | "under" | "than" | "then"
                | "just" | "very" | "also" | "even" | "all" | "any" | "some" | "more"
        )
}

fn are_homophones(a: &str, b: &str) -> bool {
    const GROUPS: &[&[&str]] = &[
        &["there", "their", "theyre"],
        &["hear", "here"],
        &["affect", "effect"],
        &["bloc", "block"],
        &["to", "too", "two"],
        &["piece", "peace"],
        &["flee", "flea"],
        &["weather", "whether"],
        &["principal", "principle"],
        &["site", "sight", "cite"],
        &["right", "write"],
        &["know", "no"],
        &["your", "youre"],
        &["misty", "missy"],
    ];
    GROUPS.iter().any(|g| g.contains(&a) && g.contains(&b))
}

fn is_inflection_pair(a: &str, b: &str) -> bool {
    if a == b || a.len() < 3 || b.len() < 3 {
        return false;
    }
    fn stems(w: &str) -> Vec<String> {
        let mut out = vec![w.to_string()];
        for suf in ["ing", "ied", "ies", "es", "ed", "s"] {
            if let Some(base) = w.strip_suffix(suf) {
                if base.len() >= 3 {
                    out.push(base.to_string());
                    if suf == "ied" || suf == "ies" {
                        out.push(format!("{base}y"));
                    }
                    if suf == "ed" || suf == "ing" {
                        out.push(format!("{base}e"));
                        let bytes = base.as_bytes();
                        if bytes.len() >= 2 && bytes[bytes.len() - 1] == bytes[bytes.len() - 2] {
                            out.push(base[..base.len() - 1].to_string());
                        }
                    }
                }
            }
        }
        out
    }
    let sa = stems(a);
    let sb = stems(b);
    sa.iter().any(|x| sb.contains(x))
}

fn char_similarity(a: &str, b: &str) -> f32 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let (n, m) = (ac.len(), bc.len());
    if n == 0 && m == 0 {
        return 1.0;
    }
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in dp.iter_mut().enumerate().take(n + 1) {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate().take(m + 1) {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(ac[i - 1] != bc[j - 1]);
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
        }
    }
    let dist = dp[n][m];
    1.0 - (dist as f32) / (n.max(m) as f32)
}

/// Each expanded token maps back to its whitespace-delimited reference word.
fn canonicalize(
    text: &str,
    detect_stutters: bool,
) -> (
    SpokenWords,
    Vec<(Vec<usize>, Vec<usize>)>,
    Vec<String>,
    Vec<usize>,
) {
    let (spoken, notes, surface) = normalize(text);
    let out = &spoken.words;

    let mut stutter_groups: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    if detect_stutters {
        let mut idx = 0;
        while idx < out.len() {
            let mut found = false;
            for k in (1..=3).rev() {
                // "I'd had enough" contains an auxiliary and a main verb.
                if k == 1 && out[idx] == "had" {
                    continue;
                }
                if idx + 2 * k <= out.len() && out[idx..idx + k] == out[idx + k..idx + 2 * k] {
                    stutter_groups.push((
                        (idx..idx + k).collect(),
                        (idx + k..idx + 2 * k).collect(),
                    ));
                    idx += 2 * k;
                    found = true;
                    break;
                }
            }
            if !found {
                idx += 1;
            }
        }
    }

    (spoken, stutter_groups, notes, surface)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal(usize, usize),
    Delete(usize),
    Insert { before: usize, hyp: usize },
    Replace(usize, usize),
}

fn align_tokens(r: &SpokenWords, h: &SpokenWords) -> Vec<Op> {
    let (n, m) = (r.words.len(), h.words.len());
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in dp.iter_mut().enumerate().take(n + 1) {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate().take(m + 1) {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            if r.matches(i - 1, h, j - 1) {
                dp[i][j] = dp[i - 1][j - 1];
            } else {
                dp[i][j] = (dp[i - 1][j - 1] + 1)
                    .min(dp[i - 1][j] + 1)
                    .min(dp[i][j - 1] + 1);
            }
        }
    }

    let mut ops = Vec::with_capacity(n + m);
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && r.matches(i - 1, h, j - 1) && dp[i][j] == dp[i - 1][j - 1] {
            ops.push(Op::Equal(i - 1, j - 1));
            i -= 1;
            j -= 1;
        } else if i > 0 && j > 0 && dp[i][j] == dp[i - 1][j - 1] + 1 {
            ops.push(Op::Replace(i - 1, j - 1));
            i -= 1;
            j -= 1;
        } else if i > 0 && dp[i][j] == dp[i - 1][j] + 1 {
            ops.push(Op::Delete(i - 1));
            i -= 1;
        } else {
            ops.push(Op::Insert {
                before: i,
                hyp: j - 1,
            });
            j -= 1;
        }
    }
    ops.reverse();
    ops
}

pub fn grade_dictation(reference: &str, hypothesis: &str, proper_nouns: &[&str]) -> GradeReport {
    let proper_set: HashSet<String> = proper_nouns
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect();
    let (r_toks, stutter_groups, r_notes, ref_words) = canonicalize(reference, true);
    let (h_toks, _, h_notes, hyp_words) = canonicalize(hypothesis, false);
    let mut word_parts = vec![0; reference.split_whitespace().count()];
    for &word in &ref_words {
        word_parts[word] += 1;
    }
    let ops = align_tokens(&r_toks, &h_toks);
    let (r_toks, h_toks) = (r_toks.words, h_toks.words);

    let deleted: HashSet<usize> = ops
        .iter()
        .filter_map(|op| match *op {
            Op::Delete(i) => Some(i),
            _ => None,
        })
        .collect();

    let mut optional_idx: HashSet<usize> = HashSet::new();
    let mut accepted_notes: Vec<String> = Vec::new();
    for (g1, g2) in &stutter_groups {
        let g1_del = g1.iter().all(|i| deleted.contains(i));
        let g2_del = g2.iter().all(|i| deleted.contains(i));
        let g1_any = g1.iter().any(|i| deleted.contains(i));
        let g2_any = g2.iter().any(|i| deleted.contains(i));
        if g1_del && !g2_any {
            optional_idx.extend(g1.iter().copied());
            accepted_notes.push("stutter_cleaned".into());
        } else if g2_del && !g1_any {
            optional_idx.extend(g2.iter().copied());
            accepted_notes.push("stutter_cleaned".into());
        }
    }

    let mut issues: Vec<DiffIssue> = Vec::new();
    let mut hard_token_errors = 0usize;

    for op in ops {
        match op {
            Op::Equal(_, _) => {}
            Op::Delete(i) => {
                if optional_idx.contains(&i) {
                    continue;
                }
                let rw = &r_toks[i];
                let tier = if is_weak_function_word(rw) {
                    DiffTier::WeakFormOmission
                } else {
                    DiffTier::ContentMiss
                };
                hard_token_errors += 1;
                issues.push(DiffIssue {
                    tier,
                    ref_index: ref_words[i],
                    ref_word_parts: word_parts[ref_words[i]],
                    in_word_extra: None,
                    ref_tokens: vec![rw.clone()],
                    hyp_tokens: vec![],
                });
            }
            Op::Insert { before, hyp } => {
                hard_token_errors += 1;
                let inside = before > 0
                    && before < ref_words.len()
                    && ref_words[before - 1] == ref_words[before];
                issues.push(DiffIssue {
                    tier: DiffTier::ExtraWord,
                    ref_index: ref_words.get(before).copied().unwrap_or(word_parts.len()),
                    ref_word_parts: 0,
                    in_word_extra: inside.then(|| {
                        [
                            hyp_words[hyp.saturating_sub(1)],
                            hyp_words[hyp],
                            hyp_words[(hyp + 1).min(hyp_words.len() - 1)],
                        ]
                    }),
                    ref_tokens: vec![],
                    hyp_tokens: vec![h_toks[hyp].clone()],
                });
            }
            Op::Replace(i, j) => {
                let rw = &r_toks[i];
                let hw = &h_toks[j];
                if proper_set.contains(rw.as_str()) && char_similarity(rw, hw) >= 0.65 {
                    accepted_notes.push(format!("proper_noun:{rw}~{hw}"));
                    continue;
                }
                let tier = if are_homophones(rw, hw) {
                    DiffTier::HomophoneOrPhonetic
                } else if is_inflection_pair(rw, hw) {
                    DiffTier::InflectionMiss
                } else {
                    DiffTier::ContentMiss
                };
                hard_token_errors += 1;
                issues.push(DiffIssue {
                    tier,
                    ref_index: ref_words[i],
                    ref_word_parts: word_parts[ref_words[i]],
                    in_word_extra: None,
                    ref_tokens: vec![rw.clone()],
                    hyp_tokens: vec![hw.clone()],
                });
            }
        }
    }

    if r_notes != h_notes && hard_token_errors == 0 {
        accepted_notes.push("contraction_or_format_equivalent".into());
    }

    let total_ref_tokens = r_toks.len().saturating_sub(optional_idx.len());
    let accuracy = if total_ref_tokens == 0 {
        if hard_token_errors == 0 { 1.0 } else { 0.0 }
    } else {
        (1.0 - (hard_token_errors as f32 / total_ref_tokens as f32)).clamp(0.0, 1.0)
    };

    GradeReport {
        passed: hard_token_errors == 0,
        accuracy,
        hard_token_errors,
        total_ref_tokens,
        issues,
        accepted_notes,
    }
}

pub(crate) fn split_word_punct(raw: &str) -> (&str, &str, &str) {
    let bytes = raw.as_bytes();
    let mut start = 0;
    while start < bytes.len() && !bytes[start].is_ascii_alphanumeric() {
        start += 1;
    }
    let mut end = bytes.len();
    while end > start && !bytes[end - 1].is_ascii_alphanumeric() {
        end -= 1;
    }
    (&raw[..start], &raw[start..end], &raw[end..])
}

/// Extracts unique lowercase unstressed weak forms and spoken contractions in order of appearance.
pub fn extract_weak_forms(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in text.split_whitespace() {
        let (_, core, _) = split_word_punct(raw);
        if core.is_empty() {
            continue;
        }
        let lower = core.to_ascii_lowercase();
        if (is_weak_function_word(&lower) || expand_contraction(&lower).is_some())
            && seen.insert(lower.clone())
        {
            out.push(lower);
        }
    }
    out
}

/// Builds a cloze-mode prompt masking weak forms, long content words (>= 6 chars), or both.
pub fn build_cloze_prompt(text: &str, mode: ClozeMaskMode) -> ClozePrompt {
    let mut tokens = Vec::new();
    let mut masked_count = 0usize;

    for raw in text.split_whitespace() {
        let (lead, core, trail) = split_word_punct(raw);
        if core.is_empty() {
            tokens.push(ClozeToken {
                display: raw.to_string(),
                answer: raw.to_string(),
                masked: false,
                is_weak_form: false,
            });
            continue;
        }

        let lower = core.to_ascii_lowercase();
        let is_weak = is_weak_function_word(&lower) || expand_contraction(&lower).is_some();
        let alpha_len = core.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let is_long_content = !is_weak && alpha_len >= 6;

        let should_mask = match mode {
            ClozeMaskMode::WeakForms => is_weak,
            ClozeMaskMode::LongContent => is_long_content,
            ClozeMaskMode::Both => is_weak || is_long_content,
        };

        let display = if should_mask {
            masked_count += 1;
            let blanks: String = core
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { '_' } else { c })
                .collect();
            format!("{lead}{blanks}{trail}")
        } else {
            raw.to_string()
        };

        tokens.push(ClozeToken {
            display,
            answer: core.to_string(),
            masked: should_mask,
            is_weak_form: is_weak,
        });
    }

    let prompt_text = tokens
        .iter()
        .map(|t| t.display.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    ClozePrompt {
        prompt_text,
        tokens,
        masked_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_12_valid_dictation_variants_have_zero_false_penalties() {
        let valid_cases: &[(&str, &str, &[&str])] = &[
            (
                "I'm hoping that you've never had a camera like this.",
                "I am hoping that you have never had a camera like this.",
                &[],
            ),
            (
                "we thought he wasn't even awake.",
                "we thought he was not even awake",
                &[],
            ),
            (
                "that is our director and she is an incredibly talented swimmer.",
                "that's our director and she's an incredibly talented swimmer",
                &[],
            ),
            (
                "he kind of thinks that he shouldn't have to wait until Monday.",
                "he kinda thinks that he should not have to wait until Monday",
                &[],
            ),
            (
                "Our team saved 35% on office supplies last spring.",
                "our team saved thirty-five percent on office supplies last spring",
                &[],
            ),
            (
                "We offer a 35% discount on books.",
                "We offer a 35 percent discount on books",
                &[],
            ),
            (
                "A band from Washington, D.C., played U.S. folk songs at a G20 event.",
                "a band from washington dc played us folk songs at a g-20 event",
                &[],
            ),
            (
                "a five-dollar ticket for a behind-the-scenes tour.",
                "a five dollar ticket for a behind the scenes tour",
                &[],
            ),
            (
                "always check the map when you're when you're hiking.",
                "always check the map when you're hiking",
                &[],
            ),
            (
                "So you can you can spot the stars above the tower.",
                "so you can spot the stars above the tower",
                &[],
            ),
            (
                "The organization studies demoralizing behavior.",
                "the organisation studies demoralising behaviour",
                &[],
            ),
            (
                "Hanoi's library welcomed To Lam and Rosalind Eleazar.",
                "hanoi's library welcomed toh lam and rosalind elazar",
                &["Hanoi", "To", "Lam", "Rosalind", "Eleazar"],
            ),
        ];

        for (idx, (r, h, proper)) in valid_cases.iter().enumerate() {
            let rep = grade_dictation(r, h, proper);
            assert!(
                rep.passed,
                "Valid case V{:02} falsely failed: {:?}",
                idx + 1,
                rep.issues
            );
            assert!((rep.accuracy - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn all_12_listening_blindspots_caught_with_exact_tier() {
        let error_cases: &[(&str, &str, DiffTier)] = &[
            (
                "painting stripes on clay pots and on wooden bowls.",
                "painting stripes on clay pots and wooden bowls",
                DiffTier::WeakFormOmission,
            ),
            (
                "watch the cat out of the corner of your eye.",
                "watch the cat out the corner your eye",
                DiffTier::WeakFormOmission,
            ),
            (
                "praised by the art club for giving her a chance to paint.",
                "praised by art club for giving her chance paint",
                DiffTier::WeakFormOmission,
            ),
            (
                "the bank sent monthly statements to my address.",
                "the bank sent monthly statement to my address",
                DiffTier::InflectionMiss,
            ),
            (
                "The guide denies hearing the bell.",
                "the guide denied hearing the bell",
                DiffTier::InflectionMiss,
            ),
            (
                "picking up their blue bag or tapping a message.",
                "pick up their blue bag or tap a message",
                DiffTier::InflectionMiss,
            ),
            (
                "new transport rules in the 27-nation bloc.",
                "new transport rules in the 27 nation block",
                DiffTier::HomophoneOrPhonetic,
            ),
            (
                "loud music can affect our sleep.",
                "loud music can effect our sleep",
                DiffTier::HomophoneOrPhonetic,
            ),
            (
                "picking up their blue bag.",
                "picking up there blue bag",
                DiffTier::HomophoneOrPhonetic,
            ),
            (
                "tapping a message or waving.",
                "typing a message or waving",
                DiffTier::ContentMiss,
            ),
            (
                "Our neighbors voted unanimously last week.",
                "our neighbors voted anonymously last week",
                DiffTier::ContentMiss,
            ),
            (
                "There's something so demoralizing about that attitude.",
                "there's something so about that attitude",
                DiffTier::ContentMiss,
            ),
        ];

        for (idx, (r, h, expected)) in error_cases.iter().enumerate() {
            let rep = grade_dictation(r, h, &[]);
            assert!(!rep.passed, "Error case E{:02} was missed!", idx + 1);
            assert!(
                rep.issues.iter().any(|iss| iss.tier == *expected),
                "Error case E{:02} wrong tier: expected {:?}, got {:?}",
                idx + 1,
                expected,
                rep.issues
            );
        }
    }

    #[test]
    fn corrections_follow_display_words_even_after_expansion() {
        // The two contractions and the hyphenated word each occupy one place in the transcript.
        let report = grade_dictation(
            "We're at the two-story house and it's near the bridge.",
            "We at the two story house and it is near bridge.",
            &[],
        );
        assert_eq!(report.issues.len(), 2);
        let first = &report.issues[0];
        assert_eq!(first.ref_index, 0);
        assert_eq!(first.ref_word_parts, 2);
        assert_eq!(first.ref_tokens, ["are"]);
        assert_eq!(report.issues[1].ref_index, 8);
        assert_eq!(report.issues[1].ref_tokens, ["the"]);
    }

    #[test]
    fn extra_words_point_to_the_gap_before_the_next_display_word() {
        let report = grade_dictation("We can go.", "Now we really can go there.", &[]);
        let gaps: Vec<_> = report.issues.iter().map(|issue| issue.ref_index).collect();
        assert_eq!(gaps, [0, 1, 3]);
        assert!(report
            .issues
            .iter()
            .all(|issue| issue.tier == DiffTier::ExtraWord));
        assert!(report
            .issues
            .iter()
            .all(|issue| issue.in_word_extra.is_none()));

        let report = grade_dictation(
            "We ate twenty-four cookies.",
            "We ate twenty or four cookies.",
            &[],
        );
        assert_eq!(report.issues[0].ref_index, 2);
        assert_eq!(report.issues[0].in_word_extra, Some([2, 3, 4]));

        let report = grade_dictation(
            "We ate twenty-four cookies.",
            "We ate twenty-or-four cookies.",
            &[],
        );
        assert_eq!(report.issues[0].in_word_extra, Some([2, 2, 2]));
    }

    #[test]
    fn extract_weak_forms_and_cloze_builder_work_on_sample_sentences() {
        let text = "There's something so demoralizing about that attitude.";
        let wf = extract_weak_forms(text);
        assert_eq!(wf, vec!["there's", "so", "that"]);

        let cloze_wf = build_cloze_prompt(text, ClozeMaskMode::WeakForms);
        assert_eq!(cloze_wf.masked_count, 3);
        assert!(cloze_wf.prompt_text.contains("demoralizing"));
        assert!(cloze_wf.prompt_text.contains("_____'_"));

        let cloze_long = build_cloze_prompt(text, ClozeMaskMode::LongContent);
        assert!(cloze_long.prompt_text.contains("There's"));
        assert!(!cloze_long.prompt_text.contains("demoralizing"));
        assert!(!cloze_long.prompt_text.contains("attitude"));
    }
}

//! Progressive Recall Cue Ladder (L0..L3), 4-step Blind Dictation Hint Ladder (L1..L4),
//! DeepCoach trait, OfflineHeuristicCoach, and optional `data/config.toml` BYOK reader.

use crate::diff::{
    expand_contraction, extract_weak_forms, is_function_or_grammar_word, is_weak_function_word,
    split_word_punct,
};
use crate::model::{BlindSpotKind, CoachNote, CoachReport, RecallCues, Segment, StructuredTip};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Counts spoken word tokens (tokens containing at least one alphanumeric character).
pub fn count_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|tok| !split_word_punct(tok).1.is_empty())
        .count()
}

/// 4-step ephemeral Blind Dictation hint ladder (`level` clamped to `1..=4`):
/// - L1: word-length blanks `____` (preserves punctuation only)
/// - L2: first-letter blanks `t____`
/// - L3: function/grammar words shown & content words masked
/// - L4: full text
pub fn hint_for_level(text: &str, level: u8) -> String {
    match level.clamp(1, 4) {
        4 => text.to_string(),
        lvl => text
            .split_whitespace()
            .map(|raw| {
                let (lead, core, trail) = split_word_punct(raw);
                if core.is_empty() {
                    return raw.to_string();
                }
                match lvl {
                    1 => {
                        let blanks = "_".repeat(core.chars().count());
                        format!("{lead}{blanks}{trail}")
                    }
                    2 => {
                        let mut chars = core.chars();
                        let first = chars.next().unwrap_or('_');
                        let rest = "_".repeat(chars.count());
                        format!("{lead}{first}{rest}{trail}")
                    }
                    3 => {
                        let lower = core.to_ascii_lowercase();
                        if is_function_or_grammar_word(&lower) {
                            raw.to_string()
                        } else {
                            let blanks = "_".repeat(core.chars().count());
                            format!("{lead}{blanks}{trail}")
                        }
                    }
                    _ => raw.to_string(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// Builds the Stage 4 Progressive Recall Cue Ladder (`L0..L3`) for Extreme Recitation.
pub fn build_recall_cues(segment: &Segment) -> RecallCues {
    let weak_forms = extract_weak_forms(&segment.text);

    // L1: mask weak forms & contractions with `___`, leaving stressed content words visible.
    let l1_content_only = segment
        .text
        .split_whitespace()
        .map(|raw| {
            let (lead, core, trail) = split_word_punct(raw);
            if core.is_empty() {
                return raw.to_string();
            }
            let lower = core.to_ascii_lowercase();
            if is_weak_function_word(&lower) || expand_contraction(&lower).is_some() {
                format!("{lead}___{trail}")
            } else {
                raw.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    // L2: extract up to 6 salient keyword anchors (content words >= 4 chars), falling back cleanly
    // on short breath groups like "for having me."
    let mut seen_kw = HashSet::new();
    let mut keywords: Vec<String> = Vec::new();
    for raw in segment.text.split_whitespace() {
        let (_, core, _) = split_word_punct(raw);
        if core.is_empty() {
            continue;
        }
        let lower = core.to_ascii_lowercase();
        let alpha_len = core.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if !is_function_or_grammar_word(&lower) && alpha_len >= 4 && seen_kw.insert(lower) {
            keywords.push(core.to_string());
        }
    }
    if keywords.is_empty() {
        for raw in segment.text.split_whitespace() {
            let (_, core, _) = split_word_punct(raw);
            if core.is_empty() {
                continue;
            }
            let lower = core.to_ascii_lowercase();
            if !is_weak_function_word(&lower) && seen_kw.insert(lower) {
                keywords.push(core.to_string());
            }
        }
    }
    if keywords.is_empty() {
        for raw in segment.text.split_whitespace() {
            let (_, core, _) = split_word_punct(raw);
            if !core.is_empty() && seen_kw.insert(core.to_ascii_lowercase()) {
                keywords.push(core.to_string());
            }
        }
    }
    if keywords.len() > 6 {
        keywords.truncate(6);
    }

    let l2_keywords = keywords.join(" · ");

    RecallCues {
        segment_id: segment.id,
        l0_full: segment.text.clone(),
        l1_content_only,
        l2_keywords,
        l3_blind: String::new(),
        keywords,
        weak_forms,
    }
}

/// Optional BYOK configuration parsed from a plain `data/config.toml` without extra crates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByokConfig {
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key_env: Option<String>,
    pub has_inline_key: bool,
}

impl ByokConfig {
    pub fn load_optional(path: impl AsRef<Path>) -> Option<Self> {
        let content = fs::read_to_string(path).ok()?;
        Self::parse_toml(&content)
    }

    pub fn parse_toml(content: &str) -> Option<Self> {
        let mut section = String::new();
        let mut provider = None;
        let mut model = None;
        let mut base_url = None;
        let mut api_key_env = None;
        let mut has_inline_key = false;

        for raw_line in content.lines() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            if !section.is_empty() && section != "coach" && section != "byok" {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().trim_matches('"').trim_matches('\'').trim();
            if val.is_empty() {
                continue;
            }
            match key.as_str() {
                "provider" => provider = Some(val.to_string()),
                "model" => model = Some(val.to_string()),
                "base_url" => base_url = Some(val.to_string()),
                "api_key_env" => api_key_env = Some(val.to_string()),
                "api_key" => has_inline_key = true,
                _ => {}
            }
        }

        let provider = provider?;
        Some(Self {
            provider,
            model: model.unwrap_or_else(|| "default".to_string()),
            base_url,
            api_key_env,
            has_inline_key,
        })
    }

    pub fn is_active(&self) -> bool {
        if self.has_inline_key {
            return true;
        }
        if let Some(env_name) = &self.api_key_env {
            return std::env::var(env_name)
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);
        }
        false
    }
}

/// Worker seam for Stage 3 Deep Understanding coaching (offline heuristic now, BYOK cloud later).
pub trait DeepCoach: Send + Sync {
    fn provider_name(&self) -> &str;
    fn analyze_segment(&self, segment: &Segment) -> CoachReport;
}

#[derive(Debug, Clone, Default)]
pub struct OfflineHeuristicCoach {
    pub byok: Option<ByokConfig>,
}

impl OfflineHeuristicCoach {
    pub fn new(byok: Option<ByokConfig>) -> Self {
        Self { byok }
    }

    pub fn from_optional_config(path: impl AsRef<Path>) -> Self {
        Self {
            byok: ByokConfig::load_optional(path),
        }
    }
}

fn weak_form_ipa_tip(word: &str) -> Option<(&'static str, &'static str)> {
    Some(match word {
        "a" => ("wf_a", "Reduced to schwa /ə/ and linked tightly onto the next noun."),
        "an" => ("wf_an", "Reduced to /ən/ before vowel-initial words."),
        "the" => ("wf_the", "Reduced to /ðə/ before consonants or /ði/ before vowels."),
        "of" => (
            "wf_of",
            "Often weakened to /əv/ or /ə/ in fast clusters (e.g. 'out of', 'kind of').",
        ),
        "to" => ("wf_to", "Reduced to /tə/ before consonants; blends into adjacent verbs."),
        "for" => ("wf_for", "Reduced to /fər/ in unstressed position."),
        "and" => ("wf_and", "Frequently reduced to /ən/ or syllabic /n/."),
        "that" => (
            "wf_that",
            "As a conjunction/relative pronoun, weakens to /ðət/ with unreleased /t/.",
        ),
        "at" => ("wf_at", "Weakens to /ət/ with flapped or unreleased /t/."),
        "from" => ("wf_from", "Weakens to /frəm/ in connected speech."),
        "her" => ("wf_her", "Initial /h/ often drops in connected speech (/ər/)."),
        "his" => ("wf_his", "Initial /h/ often drops inside phrases (/ɪz/)."),
        "have" => ("wf_have", "As an auxiliary, reduces to /əv/ or /v/."),
        "has" => ("wf_has", "As an auxiliary, reduces to /əz/ or /z/."),
        "was" => ("wf_was", "Weakens to /wəz/ when unstressed."),
        "were" => ("wf_were", "Weakens to /wər/ when unstressed."),
        "are" => ("wf_are", "Weakens to /ər/ after pronouns and nouns."),
        "in" | "on" | "by" | "with" | "as" | "or" | "but" | "if" => (
            "wf_prep_conj",
            "Unstressed preposition/conjunction; spoken quickly with reduced vowel duration.",
        ),
        _ => return None,
    })
}

const CHUNK_LEXICON: &[(&str, BlindSpotKind, &str, &str)] = &[
    (
        "for having me",
        BlindSpotKind::Pragmatic,
        "chunk_for_having_me",
        "Standard interview courtesy opener meaning 'thank you for inviting me on the show'.",
    ),
    (
        "running late",
        BlindSpotKind::Vocabulary,
        "chunk_running_late",
        "To be running late means to be behind schedule.",
    ),
    (
        "keep it together",
        BlindSpotKind::Vocabulary,
        "chunk_keep_it_together",
        "Idiom: maintain emotional composure under pressure or humiliation.",
    ),
    (
        "out of the corner of your eye",
        BlindSpotKind::Vocabulary,
        "chunk_out_of_corner_of_eye",
        "Idiom: notice something peripherally without turning your head directly toward it.",
    ),
    (
        "throw you off",
        BlindSpotKind::Vocabulary,
        "chunk_throw_you_off",
        "Phrasal verb: disrupt someone's focus, rhythm, or composure.",
    ),
    (
        "taken aback",
        BlindSpotKind::Vocabulary,
        "chunk_taken_aback",
        "Idiom: startled or surprised by an unexpected attitude or event.",
    ),
    (
        "getting in her own way",
        BlindSpotKind::Pragmatic,
        "chunk_getting_in_her_own_way",
        "Idiom: self-sabotaging through habits or reactions despite high talent.",
    ),
    (
        "in her own way",
        BlindSpotKind::Pragmatic,
        "chunk_in_her_own_way",
        "Idiom: undermining one's own progress.",
    ),
    (
        "picking up",
        BlindSpotKind::Vocabulary,
        "chunk_picking_up",
        "Phrasal verb: lifting an object (or noticing/acquiring a habit or signal).",
    ),
    (
        "take part in",
        BlindSpotKind::Vocabulary,
        "chunk_take_part_in",
        "Collocation: formally participate in an event, hearing, or activity.",
    ),
    (
        "fast-tracked",
        BlindSpotKind::Vocabulary,
        "chunk_fast_tracked",
        "News verb: accelerated through normal approval or administrative stages.",
    ),
    (
        "fast -tracked",
        BlindSpotKind::Vocabulary,
        "chunk_fast_tracked",
        "News verb: accelerated through normal approval or administrative stages.",
    ),
    (
        "under discussion",
        BlindSpotKind::Vocabulary,
        "chunk_under_discussion",
        "Formal news phrase: currently being negotiated or considered.",
    ),
    (
        "more than a decade",
        BlindSpotKind::Vocabulary,
        "chunk_more_than_a_decade",
        "Time expression: longer than ten years.",
    ),
    (
        "false statements",
        BlindSpotKind::Vocabulary,
        "chunk_false_statements",
        "Legal/news collocation: inaccurate claims made on an official record or application.",
    ),
    (
        "deliberate wrongdoing",
        BlindSpotKind::Vocabulary,
        "chunk_deliberate_wrongdoing",
        "Legal/news phrase: intentional misconduct, contrasted with an innocent mistake.",
    ),
    (
        "innocent mistake",
        BlindSpotKind::Pragmatic,
        "chunk_innocent_mistake",
        "Pragmatic framing: an unintentional error without intent to deceive.",
    ),
    (
        "faced with",
        BlindSpotKind::Vocabulary,
        "chunk_faced_with",
        "Collocation: confronting a difficult situation or constraint.",
    ),
    (
        "in the opposite direction",
        BlindSpotKind::Vocabulary,
        "chunk_in_the_opposite_direction",
        "Collocation: moving contrary to what was requested or expected.",
    ),
    (
        "stubborn inflation",
        BlindSpotKind::Vocabulary,
        "chunk_stubborn_inflation",
        "Economics collocation: persistent price growth that resists cooling down.",
    ),
    (
        "high pressure",
        BlindSpotKind::Vocabulary,
        "chunk_high_pressure",
        "Collocation: intense urgency or political/public leverage.",
    ),
    (
        "high-pressure",
        BlindSpotKind::Vocabulary,
        "chunk_high_pressure",
        "Collocation: intense urgency or political/public leverage.",
    ),
    (
        "trade deal",
        BlindSpotKind::Vocabulary,
        "chunk_trade_deal",
        "News collocation: bilateral or multilateral tariff and commerce agreement.",
    ),
    (
        "lucky enough",
        BlindSpotKind::Pragmatic,
        "chunk_lucky_enough",
        "Conversational framing softening a contrast with worse experiences.",
    ),
    (
        "vulnerable space",
        BlindSpotKind::Pragmatic,
        "chunk_vulnerable_space",
        "Emotional/creative idiom: a setting where one feels exposed to judgment.",
    ),
    (
        "hyper aware",
        BlindSpotKind::Vocabulary,
        "chunk_hyper_aware",
        "Collocation: acutely sensitive to tiny social or environmental cues.",
    ),
    (
        "kind of",
        BlindSpotKind::WeakForm,
        "chunk_kind_of",
        "Hedging discourse marker; commonly reduced to /kaɪndə/ ('kinda') in speech.",
    ),
    (
        "sort of",
        BlindSpotKind::WeakForm,
        "chunk_sort_of",
        "Hedging discourse marker; commonly reduced to /sɔːrtə/ ('sorta') in speech.",
    ),
    (
        "sorts of",
        BlindSpotKind::WeakForm,
        "chunk_sorts_of",
        "Plural quantifier phrase ('those sorts of things'); 'of' reduces to /əv/.",
    ),
    (
        "you know",
        BlindSpotKind::Pragmatic,
        "chunk_you_know",
        "Conversational filler buying planning time and signaling shared context.",
    ),
    (
        "i mean",
        BlindSpotKind::Pragmatic,
        "chunk_i_mean",
        "Conversational discourse marker introducing clarification or personal framing.",
    ),
    (
        "so far",
        BlindSpotKind::Vocabulary,
        "chunk_so_far",
        "Time adverbial meaning 'up to the present moment'.",
    ),
    (
        "right after",
        BlindSpotKind::Vocabulary,
        "chunk_right_after",
        "Collocation: immediately following an event.",
    ),
    (
        "even if",
        BlindSpotKind::Vocabulary,
        "chunk_even_if",
        "Concessive linker introducing a hypothetical condition that does not change the outcome.",
    ),
    (
        "out of",
        BlindSpotKind::WeakForm,
        "chunk_out_of",
        "Frequently reduced to /aʊtə/ or /aʊɾə/ ('outta') in natural speech.",
    ),
    (
        "piece of paper",
        BlindSpotKind::WeakForm,
        "chunk_piece_of_paper",
        "Connected-speech cluster where 'of' weakens to /ə/ between 'piece' and 'paper'.",
    ),
    (
        "come in",
        BlindSpotKind::Vocabulary,
        "chunk_come_in",
        "Phrasal verb: enter a room or become relevant.",
    ),
    (
        "came in",
        BlindSpotKind::Vocabulary,
        "chunk_came_in",
        "Phrasal verb (past): entered a room or arrived.",
    ),
];

fn contains_phrase_boundary(haystack_lower: &str, needle: &str) -> bool {
    let mut offset = 0;
    while let Some(pos) = haystack_lower[offset..].find(needle) {
        let abs_start = offset + pos;
        let abs_end = abs_start + needle.len();
        let left_ok = abs_start == 0
            || !haystack_lower.as_bytes()[abs_start - 1].is_ascii_alphanumeric();
        let right_ok = abs_end == haystack_lower.len()
            || !haystack_lower.as_bytes()[abs_end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        offset = abs_start + 1;
    }
    false
}

impl DeepCoach for OfflineHeuristicCoach {
    fn provider_name(&self) -> &str {
        "offline-heuristic"
    }

    fn analyze_segment(&self, segment: &Segment) -> CoachReport {
        let word_count = count_words(&segment.text);
        let dur_ms = segment
            .original_end_ms
            .saturating_sub(segment.original_start_ms)
            .max(250);
        let estimated_wpm = (((word_count as u64) * 60_000) / (dur_ms as u64)) as u32;

        let weak_forms = extract_weak_forms(&segment.text);

        // 1. Detect contractions and possessive/reduced forms.
        let mut contractions = Vec::new();
        let mut seen_contractions = HashSet::new();
        for raw in segment.text.split_whitespace() {
            let (_, core, _) = split_word_punct(raw);
            if core.is_empty() {
                continue;
            }
            let lower = core.to_ascii_lowercase();
            if let Some(expanded) = expand_contraction(&lower) {
                if seen_contractions.insert(lower.clone()) {
                    let expanded_str = expanded.join(" ");
                    contractions.push(CoachNote {
                        kind: BlindSpotKind::WeakForm,
                        phrase: core.to_string(),
                        explanation: format!(
                            "Spoken contraction for '{expanded_str}'; glides quickly as one rhythmic beat."
                        ),
                        code: "contraction".into(),
                        args: vec![expanded_str],
                    });
                }
            }
        }

        // 2. Detect phrasal/idiomatic/connected-speech chunks.
        let lower_text = segment.text.to_ascii_lowercase();
        let mut chunks = Vec::new();
        for &(phrase, kind, code, explanation) in CHUNK_LEXICON {
            if contains_phrase_boundary(&lower_text, phrase) {
                chunks.push(CoachNote {
                    kind,
                    phrase: phrase.to_string(),
                    explanation: explanation.to_string(),
                    code: code.to_string(),
                    args: vec![],
                });
            }
        }

        // 3. Build cadence & delivery tips.
        let mut cadence_items = Vec::new();
        if estimated_wpm >= 175 {
            cadence_items.push(StructuredTip {
                code: "pace_fast".into(),
                args: vec![estimated_wpm.to_string()],
                text: format!(
                    "Fast delivery (~{estimated_wpm} WPM): start Stage 4 chorusing at 0.85x before pushing back to 1.0x."
                ),
            });
        } else if estimated_wpm >= 120 {
            cadence_items.push(StructuredTip {
                code: "pace_natural".into(),
                args: vec![estimated_wpm.to_string()],
                text: format!(
                    "Natural native pace (~{estimated_wpm} WPM): keep function words light and land stress cleanly on content syllables."
                ),
            });
        } else {
            cadence_items.push(StructuredTip {
                code: "pace_measured".into(),
                args: vec![estimated_wpm.to_string()],
                text: format!(
                    "Measured breath-group (~{estimated_wpm} WPM): hold smooth linking across words without inserting artificial stops."
                ),
            });
        }
        if weak_forms.len() >= 4 {
            let sample = weak_forms.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
            let text = format!(
                "High weak-form density ({} items, e.g. {sample}): swallow unstressed vowels instead of pronouncing dictionary forms.",
                weak_forms.len()
            );
            cadence_items.push(StructuredTip {
                code: "weak_form_density".into(),
                args: vec![weak_forms.len().to_string(), sample],
                text,
            });
        }
        if segment.text.contains(',') {
            cadence_items.push(StructuredTip {
                code: "comma_pivot".into(),
                args: vec![],
                text: "Use commas as brief pitch-reset pivots rather than full dead-air pauses."
                    .to_string(),
            });
        }
        let cadence_tips = cadence_items.iter().map(|item| item.text.clone()).collect();

        // 4. Unified notes list (contractions + chunks + all reduced weak forms).
        let mut notes = Vec::new();
        notes.extend(contractions.clone());
        notes.extend(chunks.clone());
        for wf in &weak_forms {
            if seen_contractions.contains(wf) {
                continue;
            }
            let (code, tip) = weak_form_ipa_tip(wf).unwrap_or((
                "wf_generic",
                "Unstressed function word; typically reduced in natural connected speech.",
            ));
            notes.push(CoachNote {
                kind: BlindSpotKind::WeakForm,
                phrase: wf.clone(),
                explanation: tip.to_string(),
                code: code.to_string(),
                args: vec![],
            });
        }

        let byok_configured = self.byok.as_ref().map(ByokConfig::is_active).unwrap_or(false);

        CoachReport {
            segment_id: segment.id,
            provider: self.provider_name().to_string(),
            text: segment.text.clone(),
            word_count,
            estimated_wpm,
            weak_forms,
            contractions,
            chunks,
            cadence_tips,
            cadence_items,
            notes,
            byok_configured,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_segment() -> Segment {
        Segment {
            revision: 0,
            id: 2,
            original_start_ms: 1620,
            original_end_ms: 7140,
            padded_start_ms: 1560,
            padded_end_ms: 7230,
            text: "There's something so demoralizing about that attitude and Robin's learning how to keep it together.".into(),
        }
    }

    #[test]
    fn hint_ladder_l1_to_l4_progressively_reveals_text() {
        let text = "There's something so demoralizing about that attitude.";
        let l1 = hint_for_level(text, 1);
        let l2 = hint_for_level(text, 2);
        let l3 = hint_for_level(text, 3);
        let l4 = hint_for_level(text, 4);

        assert_eq!(l1, "_______ _________ __ ____________ _____ ____ ________.");
        assert_eq!(l2, "T______ s________ s_ d___________ a____ t___ a_______.");
        assert_eq!(l3, "There's _________ so ____________ about that ________.");
        assert_eq!(l4, text);
    }

    #[test]
    fn recall_cues_fade_from_full_to_content_to_keywords_to_blind() {
        let seg = sample_segment();
        let cues = build_recall_cues(&seg);
        assert_eq!(cues.segment_id, 2);
        assert_eq!(cues.l0_full, seg.text);
        assert!(cues.l1_content_only.contains("demoralizing"));
        assert!(cues.l1_content_only.contains("___"));
        assert!(!cues.l1_content_only.contains("There's"));
        assert!(!cues.l2_keywords.is_empty());
        assert!(cues.keywords.iter().any(|k| k == "demoralizing"));
        assert!(cues.l3_blind.is_empty());
    }

    #[test]
    fn offline_coach_detects_contractions_chunks_and_cadence() {
        let coach = OfflineHeuristicCoach::default();
        let report = coach.analyze_segment(&sample_segment());
        assert_eq!(report.provider, "offline-heuristic");
        assert!(report.contractions.iter().any(|c| c.phrase == "There's"));
        assert!(report.chunks.iter().any(|c| c.phrase == "keep it together"));
        assert!(!report.cadence_tips.is_empty());
        assert!(!report.byok_configured);
    }

    #[test]
    fn coach_report_emits_structured_codes_for_contractions_chunks_weak_forms_and_cadence() {
        let coach = OfflineHeuristicCoach::default();
        let seg = Segment {
            revision: 0,
            id: 7,
            original_start_ms: 0,
            original_end_ms: 5000,
            padded_start_ms: 0,
            padded_end_ms: 5000,
            text: "There's a fast-tracked trade deal in the works, and so it helps to keep it together for her."
                .into(),
        };
        let report = coach.analyze_segment(&seg);

        let contr = report
            .contractions
            .iter()
            .find(|c| c.phrase == "There's")
            .expect("contraction note");
        assert_eq!(contr.code, "contraction");
        assert_eq!(contr.args, vec!["there is"]);

        let keep = report
            .chunks
            .iter()
            .find(|c| c.phrase == "keep it together")
            .expect("chunk note");
        assert_eq!(keep.code, "chunk_keep_it_together");
        assert!(keep.args.is_empty());

        let fast_tracked = report
            .chunks
            .iter()
            .find(|c| c.phrase == "fast-tracked")
            .expect("fast-tracked chunk");
        assert_eq!(fast_tracked.code, "chunk_fast_tracked");
        assert!(fast_tracked.args.is_empty());

        let trade = report
            .chunks
            .iter()
            .find(|c| c.phrase == "trade deal")
            .expect("trade deal chunk");
        assert_eq!(trade.code, "chunk_trade_deal");

        // All extracted weak forms (>4) must appear in notes with exact codes.
        assert!(report.weak_forms.len() > 4);
        let note_code = |phrase: &str| {
            report
                .notes
                .iter()
                .find(|n| n.phrase == phrase)
                .map(|n| (n.code.as_str(), n.args.as_slice()))
        };
        assert_eq!(note_code("There's"), Some(("contraction", ["there is".to_string()].as_slice())));
        assert_eq!(note_code("a"), Some(("wf_a", [].as_slice())));
        assert_eq!(note_code("in"), Some(("wf_prep_conj", [].as_slice())));
        assert_eq!(note_code("the"), Some(("wf_the", [].as_slice())));
        assert_eq!(note_code("and"), Some(("wf_and", [].as_slice())));
        assert_eq!(note_code("so"), Some(("wf_generic", [].as_slice())));
        assert_eq!(note_code("it"), Some(("wf_generic", [].as_slice())));
        assert_eq!(note_code("to"), Some(("wf_to", [].as_slice())));
        assert_eq!(note_code("for"), Some(("wf_for", [].as_slice())));
        assert_eq!(note_code("her"), Some(("wf_her", [].as_slice())));

        // Cadence items match cadence_tips 1:1 with exact codes & args.
        let tip_texts: Vec<String> = report.cadence_items.iter().map(|i| i.text.clone()).collect();
        assert_eq!(report.cadence_tips, tip_texts);

        let pace = &report.cadence_items[0];
        assert_eq!(pace.code, "pace_fast");
        assert_eq!(pace.args, vec![report.estimated_wpm.to_string()]);

        let density = report
            .cadence_items
            .iter()
            .find(|i| i.code == "weak_form_density")
            .expect("weak_form_density tip");
        let expected_sample = report
            .weak_forms
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(
            density.args,
            vec![report.weak_forms.len().to_string(), expected_sample]
        );

        let comma = report
            .cadence_items
            .iter()
            .find(|i| i.code == "comma_pivot")
            .expect("comma_pivot tip");
        assert!(comma.args.is_empty());

        // Check natural and measured pace thresholds as well.
        let natural_seg = Segment {
            revision: 0,
            id: 8,
            original_start_ms: 0,
            original_end_ms: 3000,
            padded_start_ms: 0,
            padded_end_ms: 3000,
            text: "One two three four five six seven.".into(),
        };
        let natural = coach.analyze_segment(&natural_seg);
        assert_eq!(natural.cadence_items[0].code, "pace_natural");
        assert_eq!(natural.cadence_items[0].args, vec![natural.estimated_wpm.to_string()]);

        let measured_seg = Segment {
            revision: 0,
            id: 9,
            original_start_ms: 0,
            original_end_ms: 3000,
            padded_start_ms: 0,
            padded_end_ms: 3000,
            text: "One two three.".into(),
        };
        let measured = coach.analyze_segment(&measured_seg);
        assert_eq!(measured.cadence_items[0].code, "pace_measured");
        assert_eq!(
            measured.cadence_items[0].args,
            vec![measured.estimated_wpm.to_string()]
        );
    }

    #[test]
    fn byok_config_parses_minimal_toml() {
        let cfg = ByokConfig::parse_toml(
            r#"
            # optional BYOK coach settings
            [coach]
            provider = "openai-compatible"
            model = "gpt-5-mini"
            base_url = "https://api.example.com/v1"
            api_key_env = "STUDY_COACH_API_KEY"
            "#,
        )
        .expect("should parse");
        assert_eq!(cfg.provider, "openai-compatible");
        assert_eq!(cfg.model, "gpt-5-mini");
        assert_eq!(cfg.base_url.as_deref(), Some("https://api.example.com/v1"));
        assert_eq!(cfg.api_key_env.as_deref(), Some("STUDY_COACH_API_KEY"));
    }
}

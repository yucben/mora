//! Resolve one thought independently of the current practice range or coach.
use crate::model::{ClipDetail, CoreError, Segment};
use serde::Serialize;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SentenceContext {
    pub sentence: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub previous: Option<String>,
    pub next: Option<String>,
    #[serde(skip)]
    pub(crate) span: std::ops::Range<usize>,
}

impl ClipDetail {
    pub fn sentence_context(&self, segment_id: u32) -> Result<SentenceContext, CoreError> {
        let index = self.segment_index(segment_id)?;
        let span = sentence_range(&self.segments, index);
        let first = &self.segments[span.start];
        let last = &self.segments[span.end - 1];
        // Consecutive array entries can be hours apart in a partial transcript.
        let previous = span.start
            .checked_sub(1)
            .map(|i| &self.segments[i])
            .filter(|prev| first.original_start_ms.abs_diff(prev.original_end_ms) <= 2_000);
        let next = self.segments.get(span.end)
            .filter(|next| next.original_start_ms.abs_diff(last.original_end_ms) <= 2_000);
        Ok(SentenceContext {
            sentence: self.segments[span.clone()]
                .iter()
                .map(|s| s.text.trim())
                .collect::<Vec<_>>()
                .join(" "),
            span,
            start_ms: first.original_start_ms,
            end_ms: last.original_end_ms,
            previous: previous.map(|s| s.text.clone()),
            next: next.map(|s| s.text.clone()),
        })
    }
}

// Mirror ingest_worker.py's sentence boundaries. Long sentences can be split
// across timed breath groups. Bound expansion on unpunctuated transcripts.
fn continues(left: &Segment, right: &Segment) -> bool {
    let last = left
        .text
        .split_whitespace()
        .next_back()
        .unwrap_or("")
        .trim_end_matches(['"', '\'', '”', '’', ')', ']']);
    let abbreviation = matches!(
        last.to_ascii_lowercase().as_str(),
        "u.s."
            | "u.s.a."
            | "d.c."
            | "mr."
            | "mrs."
            | "ms."
            | "dr."
            | "st."
            | "jr."
            | "sr."
            | "npr."
            | "a.m."
            | "p.m."
            | "e.g."
            | "i.e."
            | "vs."
    );
    (abbreviation || !last.ends_with(['.', '?', '!']))
        && right.original_start_ms.abs_diff(left.original_end_ms) < 850
}

pub(crate) fn sentence_range(segments: &[Segment], index: usize) -> std::ops::Range<usize> {
    const MAX_SPAN_MS: u32 = 30_000;
    let mut first = index;
    let mut last = index;
    let within_limit = |a: usize, b: usize| {
        segments[b]
            .original_end_ms
            .saturating_sub(segments[a].original_start_ms)
            <= MAX_SPAN_MS
    };
    while first > 0
        && within_limit(first - 1, last)
        && continues(&segments[first - 1], &segments[first])
    {
        first -= 1;
    }
    while last + 1 < segments.len()
        && within_limit(first, last + 1)
        && continues(&segments[last], &segments[last + 1])
    {
        last += 1;
    }
    first..last + 1
}

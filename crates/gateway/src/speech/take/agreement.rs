//! Token-level agreement helpers shared by take reconciliation and
//! windowing (S-23.7). Ported from Vinnie's `stt/api/src/take/agreement*.rs`.

/// Bounded work that one range-guided alignment attempt did.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct AlignmentMetrics {
    pub(super) input_bytes: usize,
    pub(super) tokens: usize,
    pub(super) normalization_work: usize,
    pub(super) dp_cells: usize,
}

/// Why range-guided alignment of two overlapping final windows located no
/// overlap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AlignmentReason {
    /// A transcript is over the final transcript byte limit.
    TranscriptBytes,
    /// A transcript has more tokens than alignment considers, or a token
    /// longer than it normalizes.
    TokenLimit,
    /// Normalizing the tokens to align went over the normalization bounds.
    NormalizationLimit,
    /// The overlap does not lie inside one window's decode range.
    OverlapOutsideRange,
    /// No pair of boundaries aligns within the edit and coverage bounds.
    NoCandidate,
    /// Several distinct boundary pairs score alike, so none is trusted.
    AmbiguousCandidates,
}

impl AlignmentReason {
    /// The stable code that logs carry for this reason.
    pub(super) const fn code(self) -> &'static str {
        match self {
            Self::TranscriptBytes => "transcript_bytes",
            Self::TokenLimit => "token_limit",
            Self::NormalizationLimit => "normalization_limit",
            Self::OverlapOutsideRange => "overlap_outside_range",
            Self::NoCandidate => "no_candidate",
            Self::AmbiguousCandidates => "ambiguous_candidates",
        }
    }
}

/// A failed range-guided alignment: the reason and the work it did first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AlignmentFailure {
    pub(super) reason: AlignmentReason,
    pub(super) metrics: AlignmentMetrics,
}

pub(super) fn matching_token_prefix_end(previous: &str, current: &str) -> usize {
    let previous = token_spans(previous);
    let current = token_spans(current);
    previous
        .iter()
        .zip(&current)
        .take_while(|((left, _, _), (right, _, _))| left == right || equivalent_token(left, right))
        .map(|(_, (_, _, end))| *end)
        .last()
        .unwrap_or(0)
}

/// Lowercase alphanumerics of a token that has any, else the token itself, so
/// two forms are equal exactly when `matching_token_prefix_end` matches the
/// tokens.
pub(super) fn normalized_token(token: &str) -> String {
    if token.chars().any(char::is_alphanumeric) {
        folded(token).collect()
    } else {
        token.to_owned()
    }
}

/// Whitespace-separated tokens of `text` with their byte start and end.
pub(crate) fn token_spans(text: &str) -> Vec<(&str, usize, usize)> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, character) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (start, character.is_whitespace()) {
            (None, false) => start = Some(index),
            (Some(begin), true) => {
                tokens.push((&text[begin..index], begin, index));
                start = None;
            }
            _ => {}
        }
    }
    tokens
}

pub(super) fn equivalent_token(left: &str, right: &str) -> bool {
    left.chars().any(char::is_alphanumeric) && folded(left).eq(folded(right))
}

/// Lowercase alphanumerics of `token`, the one fold that both
/// `equivalent_token` and `normalized_token` compare.
fn folded(token: &str) -> impl Iterator<Item = char> {
    token
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
}

use std::cmp::Ordering;
use std::ops::Range;
use std::ops::RangeInclusive;

const ALIGNMENT_TOKEN_BAND: usize = 8;
const MAX_ALIGNMENT_TOKENS: usize = 96;
const MAX_CONSIDERED_TOKENS: usize = 256;
pub(crate) const MAX_FINAL_TRANSCRIPT_BYTES: usize = 16 * 1024;
const MAX_NORMALIZED_TOKEN_BYTES: usize = 128;
const MAX_NORMALIZATION_WORK: usize = MAX_ALIGNMENT_TOKENS * 2 * MAX_NORMALIZED_TOKEN_BYTES;
const MAX_EDIT_RATIO_DENOMINATOR: usize = 5;
const MIN_COVERAGE_NUMERATOR: usize = 2;
const MIN_COVERAGE_DENOMINATOR: usize = 3;
const MAX_ALIGNMENT_DP_CELLS: usize = (ALIGNMENT_TOKEN_BAND * 2 + 1)
    * (ALIGNMENT_TOKEN_BAND * 2 + 1)
    * MAX_ALIGNMENT_TOKENS
    * MAX_ALIGNMENT_TOKENS;

#[derive(Debug)]
struct AlignmentToken {
    normalized: String,
    start: usize,
    end: usize,
}

#[derive(Clone, Copy, Debug)]
struct Alignment {
    previous_start: usize,
    current_end: usize,
    edits: usize,
    aligned_tokens: usize,
    evidence_tokens: usize,
    proximity: usize,
}

#[derive(Clone, Copy, Debug)]
struct TranscriptShape {
    tokens: usize,
}

struct AlignmentSearch<'a> {
    previous_tokens: &'a [AlignmentToken],
    current_tokens: &'a [AlignmentToken],
    previous_first: usize,
    previous_candidates: RangeInclusive<usize>,
    current_candidates: RangeInclusive<usize>,
    previous_estimate: usize,
    current_estimate: usize,
    projected_previous: usize,
    projected_current: usize,
}

pub(in crate::speech::take) const fn final_transcript_within_limit(text: &str) -> bool {
    text.len() <= MAX_FINAL_TRANSCRIPT_BYTES
}

/// Byte offset in `previous` where the overlap with `current` begins, found by
/// aligning the tail of `previous` with the head of `current`.
///
/// # Errors
/// Returns why no single alignment was found, with the work the attempt did.
pub(in crate::speech::take) fn range_guided_suffix_prefix_start(
    previous: &str,
    previous_range: Range<u64>,
    current: &str,
    current_range: Range<u64>,
    overlap: Range<u64>,
) -> Result<usize, AlignmentFailure> {
    let (start, metrics) = range_guided_suffix_prefix_start_with_metrics(
        previous,
        previous_range,
        current,
        current_range,
        overlap,
    );
    start.map_err(|reason| AlignmentFailure { reason, metrics })
}

fn range_guided_suffix_prefix_start_with_metrics(
    previous: &str,
    previous_range: Range<u64>,
    current: &str,
    current_range: Range<u64>,
    overlap: Range<u64>,
) -> (Result<usize, AlignmentReason>, AlignmentMetrics) {
    let mut metrics = AlignmentMetrics {
        input_bytes: previous.len().saturating_add(current.len()),
        ..AlignmentMetrics::default()
    };
    if !final_transcript_within_limit(previous) || !final_transcript_within_limit(current) {
        return (Err(AlignmentReason::TranscriptBytes), metrics);
    }
    let Some(previous_shape) = scan_transcript(previous, &mut metrics) else {
        return (Err(AlignmentReason::TokenLimit), metrics);
    };
    let Some(current_shape) = scan_transcript(current, &mut metrics) else {
        return (Err(AlignmentReason::TokenLimit), metrics);
    };
    let Some(previous_estimate) =
        projected_boundary(overlap.start, &previous_range, previous_shape.tokens)
    else {
        return (Err(AlignmentReason::OverlapOutsideRange), metrics);
    };
    let Some(current_estimate) =
        projected_boundary(overlap.end, &current_range, current_shape.tokens)
    else {
        return (Err(AlignmentReason::OverlapOutsideRange), metrics);
    };
    let previous_candidates = candidate_boundaries(
        previous_estimate,
        0,
        previous_shape.tokens.saturating_sub(1),
    );
    let current_candidates = candidate_boundaries(current_estimate, 1, current_shape.tokens);
    let previous_first = (*previous_candidates.start())
        .max(previous_shape.tokens.saturating_sub(MAX_ALIGNMENT_TOKENS));
    let current_last = (*current_candidates.end()).min(MAX_ALIGNMENT_TOKENS);
    let Some(previous_tokens) = collect_tokens(
        previous,
        previous_first..previous_shape.tokens,
        &mut metrics,
    ) else {
        return (Err(AlignmentReason::NormalizationLimit), metrics);
    };
    let Some(current_tokens) = collect_tokens(current, 0..current_last, &mut metrics) else {
        return (Err(AlignmentReason::NormalizationLimit), metrics);
    };
    let search = AlignmentSearch {
        previous_tokens: &previous_tokens,
        current_tokens: &current_tokens,
        previous_first,
        previous_candidates,
        current_candidates,
        previous_estimate,
        current_estimate,
        projected_previous: previous_shape.tokens.saturating_sub(previous_estimate),
        projected_current: current_estimate,
    };
    let mut candidates = search.candidates(&mut metrics);
    candidates.sort_by(|left, right| compare_alignment(*left, *right));
    let Some(best) = candidates.first().copied() else {
        return (Err(AlignmentReason::NoCandidate), metrics);
    };
    if candidates
        .iter()
        .skip(1)
        .copied()
        .any(|candidate| similarly_scored_distinct(best, candidate))
    {
        return (Err(AlignmentReason::AmbiguousCandidates), metrics);
    }
    (
        Ok(search.previous_tokens[best.previous_start - search.previous_first].start),
        metrics,
    )
}

/// Byte end in `displayed` of the token that the last token of `final_text`
/// aligns with, when the `anchor` displayed tokens ending there equal the
/// final's last `anchor` tokens.
///
/// Both texts start at the same audio, so the final's last tokens align with
/// the displayed tokens from the same index through an end within the token
/// band of the final's token count. The lowest edit ratio wins, then the end
/// nearest that count, then the later end.
pub(in crate::speech::take) fn anchored_final_end(
    final_text: &str,
    displayed: &str,
    anchor: usize,
) -> Option<usize> {
    let mut metrics = AlignmentMetrics::default();
    if anchor == 0
        || !final_transcript_within_limit(final_text)
        || !final_transcript_within_limit(displayed)
    {
        return None;
    }
    let final_count = scan_transcript(final_text, &mut metrics)?.tokens;
    let displayed_count = scan_transcript(displayed, &mut metrics)?.tokens;
    let first = final_count.saturating_sub(MAX_ALIGNMENT_TOKENS);
    let ends = candidate_boundaries(final_count, first + anchor, displayed_count);
    if final_count < anchor || ends.is_empty() {
        return None;
    }
    let final_tokens = collect_tokens(final_text, first..final_count, &mut metrics)?;
    let displayed_tokens = collect_tokens(displayed, first..*ends.end(), &mut metrics)?;
    let mut best: Option<(usize, usize, usize)> = None;
    for end in ends {
        let Some(span) = displayed_tokens.get(..end - first) else {
            continue;
        };
        let aligned = span.len().max(final_tokens.len());
        let max_edits = aligned / MAX_EDIT_RATIO_DENOMINATOR;
        if span.len().abs_diff(final_tokens.len()) > max_edits {
            continue;
        }
        let Some(edits) = bounded_edit_distance(&final_tokens, span, max_edits, &mut metrics)
        else {
            continue;
        };
        if best.is_none_or(|(best_end, best_edits, best_aligned)| {
            (edits * best_aligned)
                .cmp(&(best_edits * aligned))
                .then_with(|| {
                    end.abs_diff(final_count)
                        .cmp(&best_end.abs_diff(final_count))
                })
                .then_with(|| best_end.cmp(&end))
                .is_lt()
        }) {
            best = Some((end, edits, aligned));
        }
    }
    let (end, _, _) = best?;
    let anchored = displayed_tokens.get(end - first - anchor..end - first)?;
    let tail = final_tokens.get(final_tokens.len().checked_sub(anchor)?..)?;
    if anchored
        .iter()
        .zip(tail)
        .all(|(shown, spoken)| shown.normalized == spoken.normalized)
    {
        anchored.last().map(|token| token.end)
    } else {
        None
    }
}

impl AlignmentSearch<'_> {
    fn candidates(&self, metrics: &mut AlignmentMetrics) -> Vec<Alignment> {
        let previous_tolerance = boundary_tolerance(self.projected_previous);
        let current_tolerance = boundary_tolerance(self.projected_current);
        let mut candidates = Vec::with_capacity((ALIGNMENT_TOKEN_BAND * 2 + 1).pow(2));
        for previous_start in self.previous_candidates.clone() {
            if previous_start < self.previous_first
                || previous_start.abs_diff(self.previous_estimate) > previous_tolerance
            {
                continue;
            }
            let previous_suffix = &self.previous_tokens[previous_start - self.previous_first..];
            for current_end in self.current_candidates.clone() {
                if current_end > self.current_tokens.len()
                    || current_end.abs_diff(self.current_estimate) > current_tolerance
                {
                    continue;
                }
                let current_prefix = &self.current_tokens[..current_end];
                let aligned_tokens = previous_suffix.len().max(current_prefix.len());
                if aligned_tokens == 0 || aligned_tokens > MAX_ALIGNMENT_TOKENS {
                    continue;
                }
                let max_edits = aligned_tokens / MAX_EDIT_RATIO_DENOMINATOR;
                if previous_suffix.len().abs_diff(current_prefix.len()) > max_edits {
                    continue;
                }
                let maximum_evidence = previous_suffix.len().min(current_prefix.len());
                if !covers_projected_overlap(
                    maximum_evidence,
                    self.projected_previous,
                    self.projected_current,
                ) {
                    continue;
                }
                let Some(edits) =
                    bounded_edit_distance(previous_suffix, current_prefix, max_edits, metrics)
                else {
                    continue;
                };
                let evidence_tokens = aligned_tokens.saturating_sub(edits);
                if !covers_projected_overlap(
                    evidence_tokens,
                    self.projected_previous,
                    self.projected_current,
                ) {
                    continue;
                }
                candidates.push(Alignment {
                    previous_start,
                    current_end,
                    edits,
                    aligned_tokens,
                    evidence_tokens,
                    proximity: previous_start.abs_diff(self.previous_estimate)
                        + current_end.abs_diff(self.current_estimate),
                });
            }
        }
        candidates
    }
}

fn scan_transcript(text: &str, metrics: &mut AlignmentMetrics) -> Option<TranscriptShape> {
    let mut tokens = 0;
    let mut start = None;
    let mut has_alphanumeric = false;
    for (index, character) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (start, character.is_whitespace()) {
            (None, false) => {
                start = Some(index);
                has_alphanumeric = character.is_alphanumeric();
            }
            (Some(_), false) => has_alphanumeric |= character.is_alphanumeric(),
            (Some(begin), true) => {
                metrics.tokens += usize::from(has_alphanumeric);
                if index.saturating_sub(begin) > MAX_NORMALIZED_TOKEN_BYTES {
                    return None;
                }
                if has_alphanumeric {
                    tokens += 1;
                    if tokens > MAX_CONSIDERED_TOKENS {
                        return None;
                    }
                }
                start = None;
                has_alphanumeric = false;
            }
            _ => {}
        }
    }
    Some(TranscriptShape { tokens })
}

fn collect_tokens(
    text: &str,
    selected: Range<usize>,
    metrics: &mut AlignmentMetrics,
) -> Option<Vec<AlignmentToken>> {
    let mut tokens = Vec::with_capacity(selected.len().min(MAX_ALIGNMENT_TOKENS));
    let mut token_index = 0;
    let mut start = None;
    let mut has_alphanumeric = false;
    for (index, character) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (start, character.is_whitespace()) {
            (None, false) => {
                start = Some(index);
                has_alphanumeric = character.is_alphanumeric();
            }
            (Some(_), false) => has_alphanumeric |= character.is_alphanumeric(),
            (Some(begin), true) => {
                if has_alphanumeric && selected.contains(&token_index) {
                    let normalized = normalize_token(&text[begin..index], metrics)?;
                    tokens.push(AlignmentToken {
                        normalized,
                        start: begin,
                        end: index,
                    });
                }
                if has_alphanumeric {
                    token_index += 1;
                }
                start = None;
                has_alphanumeric = false;
                if token_index >= selected.end {
                    break;
                }
            }
            _ => {}
        }
    }
    Some(tokens)
}

fn normalize_token(token: &str, metrics: &mut AlignmentMetrics) -> Option<String> {
    let mut normalized = String::with_capacity(token.len().min(MAX_NORMALIZED_TOKEN_BYTES));
    for character in token.chars() {
        metrics.normalization_work = metrics.normalization_work.saturating_add(1);
        if metrics.normalization_work > MAX_NORMALIZATION_WORK {
            return None;
        }
        if character.is_alphanumeric() {
            for lowercase in character.to_lowercase() {
                if normalized.len().saturating_add(lowercase.len_utf8())
                    > MAX_NORMALIZED_TOKEN_BYTES
                {
                    return None;
                }
                normalized.push(lowercase);
            }
        }
    }
    Some(normalized)
}

fn projected_boundary(point: u64, range: &Range<u64>, token_count: usize) -> Option<usize> {
    let length = range.end.checked_sub(range.start)?;
    let offset = point.checked_sub(range.start)?;
    if length == 0 || point > range.end {
        return None;
    }
    let numerator = u128::from(offset)
        .saturating_mul(token_count as u128)
        .saturating_add(u128::from(length / 2));
    usize::try_from(numerator / u128::from(length))
        .ok()
        .map(|boundary| boundary.min(token_count))
}

fn candidate_boundaries(estimate: usize, minimum: usize, maximum: usize) -> RangeInclusive<usize> {
    let start = estimate.saturating_sub(ALIGNMENT_TOKEN_BAND).max(minimum);
    let end = estimate.saturating_add(ALIGNMENT_TOKEN_BAND).min(maximum);
    start..=end
}

fn boundary_tolerance(projected_overlap_tokens: usize) -> usize {
    projected_overlap_tokens
        .div_ceil(4)
        .clamp(2, ALIGNMENT_TOKEN_BAND)
}

fn covers_projected_overlap(
    evidence_tokens: usize,
    projected_previous: usize,
    projected_current: usize,
) -> bool {
    evidence_tokens * MIN_COVERAGE_DENOMINATOR >= projected_previous * MIN_COVERAGE_NUMERATOR
        && evidence_tokens * MIN_COVERAGE_DENOMINATOR >= projected_current * MIN_COVERAGE_NUMERATOR
}

fn compare_alignment(left: Alignment, right: Alignment) -> Ordering {
    (left.edits * right.aligned_tokens)
        .cmp(&(right.edits * left.aligned_tokens))
        .then_with(|| left.proximity.cmp(&right.proximity))
        .then_with(|| right.evidence_tokens.cmp(&left.evidence_tokens))
        .then_with(|| right.aligned_tokens.cmp(&left.aligned_tokens))
        .then_with(|| left.previous_start.cmp(&right.previous_start))
        .then_with(|| left.current_end.cmp(&right.current_end))
}

fn similarly_scored_distinct(left: Alignment, right: Alignment) -> bool {
    let same_edit_ratio = left.edits * right.aligned_tokens == right.edits * left.aligned_tokens;
    same_edit_ratio
        && left.proximity.abs_diff(right.proximity) <= 1
        && (left.previous_start != right.previous_start || left.current_end != right.current_end)
}

fn bounded_edit_distance(
    left: &[AlignmentToken],
    right: &[AlignmentToken],
    max_edits: usize,
    metrics: &mut AlignmentMetrics,
) -> Option<usize> {
    let mut previous = (0..=right.len()).collect::<Vec<_>>();
    let mut current = vec![0; right.len() + 1];
    for (left_index, left_token) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_token) in right.iter().enumerate() {
            if metrics.dp_cells >= MAX_ALIGNMENT_DP_CELLS {
                return None;
            }
            metrics.dp_cells = metrics.dp_cells.saturating_add(1);
            let substitution = usize::from(left_token.normalized != right_token.normalized);
            current[right_index + 1] = (previous[right_index + 1] + 1)
                .min(current[right_index] + 1)
                .min(previous[right_index] + substitution);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    (previous[right.len()] <= max_edits).then_some(previous[right.len()])
}

/// Tokens after the projected one that a punctuation boundary may snap to.
const PUNCTUATION_TOKEN_BAND: usize = 3;
/// The projected token and the band after it.
#[cfg(test)]
const MAX_PUNCTUATION_TOKENS: usize = PUNCTUATION_TOKEN_BAND + 1;
const MAX_PROJECTION_TOKENS: usize = MAX_FINAL_TRANSCRIPT_BYTES.div_ceil(2);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::speech::take) struct ProjectionMetrics {
    pub(in crate::speech::take) input_bytes: usize,
    pub(in crate::speech::take) tokens: usize,
    pub(in crate::speech::take) audio_before_overlap: u64,
    pub(in crate::speech::take) audio_total: u64,
    pub(in crate::speech::take) rounded_tokens: usize,
    pub(in crate::speech::take) selected_tokens: usize,
    pub(in crate::speech::take) punctuation_examined: usize,
    pub(in crate::speech::take) punctuation_candidates: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::speech::take) struct ProjectedPrefix {
    pub(in crate::speech::take) byte_end: usize,
    pub(in crate::speech::take) metrics: ProjectionMetrics,
}

/// The prefix of `previous` that lies before `overlap_start`, cut after the
/// projected token or the one punctuated token within the band after it.
pub(in crate::speech::take) fn projected_prefix_end(
    previous: &str,
    previous_range: Range<u64>,
    overlap_start: u64,
) -> Option<ProjectedPrefix> {
    project(previous, previous_range, overlap_start, true)
}

/// The prefix of `text` that lies before `overlap_end`, cut exactly after the
/// projected token with no punctuation search. A sparse successor's words
/// after the cut are the only record of audio the predecessor never covered,
/// so a forward snap to a clause boundary would drop them. Ties round toward
/// the earlier token, so the error is a repeated word at the seam, not a lost
/// one.
pub(in crate::speech::take) fn projected_token_end(
    text: &str,
    range: Range<u64>,
    overlap_end: u64,
) -> Option<ProjectedPrefix> {
    project(text, range, overlap_end, false)
}

fn project(
    previous: &str,
    previous_range: Range<u64>,
    overlap_start: u64,
    snap_to_punctuation: bool,
) -> Option<ProjectedPrefix> {
    if previous.len() > MAX_FINAL_TRANSCRIPT_BYTES {
        return None;
    }
    let audio_total = previous_range.end.checked_sub(previous_range.start)?;
    let audio_before_overlap = overlap_start.checked_sub(previous_range.start)?;
    if audio_total == 0 || audio_before_overlap > audio_total {
        return None;
    }
    let tokens = count_tokens(previous)?;
    let rounded_tokens = project_tokens(audio_before_overlap, audio_total, tokens)?.min(tokens);
    let cut = locate_cut(previous, tokens, rounded_tokens, snap_to_punctuation);
    Some(ProjectedPrefix {
        byte_end: cut.byte_end,
        metrics: ProjectionMetrics {
            input_bytes: previous.len(),
            tokens,
            audio_before_overlap,
            audio_total,
            rounded_tokens,
            selected_tokens: cut.selected_tokens,
            punctuation_examined: cut.punctuation_examined,
            punctuation_candidates: cut.punctuation_candidates,
        },
    })
}

fn count_tokens(text: &str) -> Option<usize> {
    let mut tokens = 0_usize;
    let mut inside = false;
    for character in text.chars() {
        if character.is_whitespace() {
            if inside {
                tokens = tokens.checked_add(1)?;
                if tokens > MAX_PROJECTION_TOKENS {
                    return None;
                }
                inside = false;
            }
        } else {
            inside = true;
        }
    }
    if inside {
        tokens = tokens.checked_add(1)?;
    }
    (tokens <= MAX_PROJECTION_TOKENS).then_some(tokens)
}

fn project_tokens(before: u64, total: u64, tokens: usize) -> Option<usize> {
    let numerator = u128::from(before).checked_mul(tokens as u128)?;
    let denominator = u128::from(total);
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    // Exact half-token ties stay on the prior side so estimation never claims
    // an extra overlap token merely because the transcript density is unknown.
    let rounded = quotient.checked_add(u128::from(remainder.checked_mul(2)? > denominator))?;
    usize::try_from(rounded).ok()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LocatedCut {
    byte_end: usize,
    selected_tokens: usize,
    punctuation_examined: usize,
    punctuation_candidates: usize,
}

/// Cuts after the projected token, or, when `snap_to_punctuation` is set,
/// after the one punctuated token within the band after it. Never before the
/// projected token: the successor window starts at the overlap, so words
/// before the projection exist only in this text, and a cut ahead of the
/// projection drops them.
fn locate_cut(
    text: &str,
    tokens: usize,
    projected: usize,
    snap_to_punctuation: bool,
) -> LocatedCut {
    let prefer_punctuation = snap_to_punctuation && projected > 0 && projected < tokens;
    let candidate_start = projected.max(1);
    let candidate_end = projected.saturating_add(PUNCTUATION_TOKEN_BAND).min(tokens);
    let mut token_start = None;
    let mut token_index = 0;
    let mut projected_end = 0;
    let mut punctuation_end = 0;
    let mut punctuation_index = 0;
    let mut punctuation_examined = 0;
    let mut punctuation_candidates = 0;
    for (byte_index, character) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (token_start, character.is_whitespace()) {
            (None, false) => token_start = Some(byte_index),
            (Some(start), true) => {
                token_index += 1;
                if token_index == projected {
                    projected_end = byte_index;
                }
                if prefer_punctuation && (candidate_start..=candidate_end).contains(&token_index) {
                    punctuation_examined += 1;
                    if is_punctuation_boundary(&text[start..byte_index]) {
                        punctuation_candidates += 1;
                        punctuation_end = byte_index;
                        punctuation_index = token_index;
                    }
                }
                token_start = None;
            }
            _ => {}
        }
    }
    if punctuation_candidates == 1 {
        LocatedCut {
            byte_end: punctuation_end,
            selected_tokens: punctuation_index,
            punctuation_examined,
            punctuation_candidates,
        }
    } else {
        LocatedCut {
            byte_end: projected_end,
            selected_tokens: projected,
            punctuation_examined,
            punctuation_candidates,
        }
    }
}

fn is_punctuation_boundary(token: &str) -> bool {
    token.chars().next_back().is_some_and(|character| {
        matches!(
            character,
            '.' | '!' | '?' | ',' | ';' | ':' | '。' | '！' | '？' | '，' | '；' | '：'
        )
    })
}

#[cfg(test)]
mod tests {
    use super::range_guided_suffix_prefix_start;
    use super::{AlignmentReason, equivalent_token, matching_token_prefix_end, normalized_token};

    #[test]
    fn s23_7_normalized_forms_are_equal_exactly_when_the_tokens_match() {
        for (left, right) in [
            ("Ask", "ask"),
            ("not,", "not"),
            ("now", "not"),
            ("...", "..."),
            ("...", "?!"),
            ("way?", "?"),
            ("?", "way?"),
        ] {
            assert_eq!(
                normalized_token(left) == normalized_token(right),
                matching_token_prefix_end(left, right) > 0,
                "{left:?} against {right:?}"
            );
        }
    }

    #[test]
    fn s23_7_matching_token_prefix_end_ignores_punctuation_and_case_differences() {
        assert_eq!(
            matching_token_prefix_end("ask not, what", "ask not what"),
            "ask not what".len()
        );
        assert_eq!(
            matching_token_prefix_end("Ask not what", "ask not what"),
            "ask not what".len()
        );
        assert_eq!(
            matching_token_prefix_end("ask not what", "ask now what"),
            "ask".len()
        );
        assert_eq!(
            matching_token_prefix_end("so ... then", "so ... than"),
            "so ...".len(),
            "an identical punctuation-only token still matches"
        );
    }

    #[test]
    fn s23_7_punctuation_only_tokens_never_establish_overlap() {
        assert!(!equivalent_token("...", "?!"));
        assert_eq!(
            range_guided_suffix_prefix_start(
                "canonical ...",
                0..100,
                "?! replacement",
                50..150,
                50..100,
            )
            .map_err(|failure| failure.reason),
            Err(AlignmentReason::NoCandidate)
        );
    }
}

#[cfg(test)]
mod projection_tests {
    use super::*;

    #[test]
    fn s23_7_projection_uses_u128_nearest_rounding_with_ties_earlier() {
        assert_eq!(project_tokens(1, 4, 2), Some(0));
        assert_eq!(project_tokens(3, 4, 2), Some(1));
        assert_eq!(project_tokens(u64::MAX - 1, u64::MAX, 2), Some(2));

        let origin = u64::MAX - 160;
        let projected = projected_prefix_end(
            "zero one two three four five six seven eight nine",
            origin..u64::MAX,
            origin + 32,
        )
        .expect("near-u64-limit projection remains bounded");
        assert_eq!(projected.metrics.rounded_tokens, 2);
        assert_eq!(
            &"zero one two three four five six seven eight nine"[..projected.byte_end],
            "zero one"
        );
    }

    #[test]
    fn s23_7_one_nearby_sentence_or_clause_boundary_wins_uniquely() {
        let projected = projected_prefix_end("one two three, four five six seven", 0..70, 20)
            .expect("bounded projection succeeds");
        assert_eq!(projected.metrics.rounded_tokens, 2);
        assert_eq!(projected.metrics.selected_tokens, 3);
        assert_eq!(projected.metrics.punctuation_candidates, 1);
        assert_eq!(
            &"one two three, four five six seven"[..projected.byte_end],
            "one two three,"
        );
    }

    #[test]
    fn s23_7_ambiguous_or_distant_punctuation_keeps_the_projected_boundary() {
        let ambiguous = projected_prefix_end("one two, three four, five six", 0..60, 20)
            .expect("ambiguous projection succeeds");
        assert_eq!(ambiguous.metrics.rounded_tokens, 2);
        assert_eq!(ambiguous.metrics.selected_tokens, 2);
        assert_eq!(ambiguous.metrics.punctuation_candidates, 2);

        let distant = projected_prefix_end("one two three four five six, seven", 0..70, 20)
            .expect("distant projection succeeds");
        assert_eq!(distant.metrics.selected_tokens, 2);
        assert_eq!(distant.metrics.punctuation_candidates, 0);
        assert!(distant.metrics.punctuation_examined <= MAX_PUNCTUATION_TOKENS);
    }

    #[test]
    fn s23_7_locate_cut_never_picks_a_token_before_the_projected_one() {
        let text = "one, two three four five six seven";
        let projected = projected_prefix_end(text, 0..70, 30).expect("bounded projection succeeds");
        assert_eq!(projected.metrics.rounded_tokens, 3);
        assert_eq!(
            projected.metrics.punctuation_candidates, 0,
            "the comma at token 1 lies before the projected token 3"
        );
        assert_eq!(projected.metrics.selected_tokens, 3);
        assert_eq!(&text[..projected.byte_end], "one, two three");

        let at_projected = projected_prefix_end("one two three, four five six seven", 0..70, 30)
            .expect("bounded projection succeeds");
        assert_eq!(at_projected.metrics.rounded_tokens, 3);
        assert_eq!(at_projected.metrics.selected_tokens, 3);
        assert_eq!(at_projected.metrics.punctuation_candidates, 1);
        assert_eq!(at_projected.metrics.punctuation_examined, 4);
    }

    #[test]
    fn s23_7_projected_token_end_cuts_at_the_projected_token_without_a_punctuation_snap() {
        let text = "one two three, four five six seven";
        let snapped = projected_prefix_end(text, 0..70, 20).expect("bounded projection succeeds");
        assert_eq!(snapped.metrics.selected_tokens, 3);

        let exact = projected_token_end(text, 0..70, 20).expect("bounded projection succeeds");
        assert_eq!(exact.metrics.rounded_tokens, 2);
        assert_eq!(exact.metrics.selected_tokens, 2);
        assert_eq!(exact.metrics.punctuation_examined, 0);
        assert_eq!(exact.metrics.punctuation_candidates, 0);
        assert_eq!(&text[..exact.byte_end], "one two");

        let whole = projected_token_end(text, 0..70, 70).expect("bounded projection succeeds");
        assert_eq!(&text[..whole.byte_end], text);
        let none = projected_token_end(text, 0..70, 0).expect("bounded projection succeeds");
        assert_eq!(none.byte_end, 0);
    }

    #[test]
    fn s23_7_byte_token_and_punctuation_bounds_cover_worst_case_input() {
        let maximum = std::iter::repeat_n("x", MAX_PROJECTION_TOKENS)
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(maximum.len(), MAX_FINAL_TRANSCRIPT_BYTES - 1);
        let projected = projected_prefix_end(&maximum, 0..u64::MAX, u64::MAX / 2)
            .expect("maximum token input remains bounded");
        assert_eq!(projected.metrics.tokens, MAX_PROJECTION_TOKENS);
        assert!(projected.metrics.punctuation_examined <= MAX_PUNCTUATION_TOKENS);
        assert!(
            projected_prefix_end(&format!("{maximum} xx"), 0..u64::MAX, u64::MAX / 2,).is_none()
        );
    }
}

#[cfg(test)]
#[path = "agreement-final_overlap-tests.rs"]
mod final_overlap_tests;

//! Whole-window interim state that merges hypotheses with the live prefix.

use crate::speech::segment::SpeechBefore;
use crate::speech::take::InterimSnapshot;
use crate::speech::take::LivePrefixSnapshot;
use crate::speech::take::agreement::equivalent_token;
use crate::speech::take::agreement::normalized_token;
use crate::speech::take::agreement::token_spans;
use crate::speech::take::append_transcript;
use std::ops::Range;

const MAX_PENDING_ACCEPTED_HYPOTHESES: usize = 2_048;
const MIN_LEADING_REPLACEMENT_TOKENS: usize = 2;
/// Inverse of the largest share of an anchored suffix's aligned tokens that
/// a fast pass may change and still re-derive the suffix.
const REDERIVED_EDIT_DENOMINATOR: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AcceptedHypothesisCapacity;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AcceptedHypothesis {
    range: Range<u64>,
    text: String,
}

impl AcceptedHypothesis {
    pub(super) fn new(range: Range<u64>, text: String) -> Self {
        Self { range, text }
    }

    pub(super) fn range(&self) -> Range<u64> {
        self.range.clone()
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }
}

/// The hypotheses a window renders after its live prefix: the pending ones,
/// shown agreed, then the active one regardless of its range end, with the
/// byte end of its agreed text.
#[derive(Clone, Debug, Default)]
pub(super) struct ShownHypotheses {
    pending: Vec<AcceptedHypothesis>,
    active: Option<(AcceptedHypothesis, usize)>,
}

impl ShownHypotheses {
    /// Text shown for audio after sample `samples` and the byte end of its
    /// agreed prefix.
    pub(super) fn after(&self, samples: u64) -> (String, usize) {
        let mut text = String::new();
        for pending in self
            .pending
            .iter()
            .filter(|pending| pending.range.end > samples)
        {
            append_transcript(&mut text, pending.text());
        }
        let Some((active, agreed_end)) = self
            .active
            .as_ref()
            .filter(|(active, _)| active.range.end > samples)
        else {
            let agreed = text.len();
            return (text, agreed);
        };
        append_transcript(&mut text, active.text[..*agreed_end].trim());
        let agreed = text.len();
        append_transcript(&mut text, active.text[*agreed_end..].trim());
        (text, agreed)
    }
}

#[derive(Debug, Default)]
pub(super) struct WholeWindowState {
    segment_start: u64,
    window_start: Option<u64>,
    active: String,
    active_range: Option<Range<u64>>,
    agreement: Agreement,
    pending: Vec<AcceptedHypothesis>,
    last: Option<InterimSnapshot>,
    /// Coverage end of the live prefix whose anchored suffix seeded the
    /// active text, so each suffix seeds it once.
    seeded_through: Option<u64>,
}

impl WholeWindowState {
    #[cfg(test)]
    fn next(
        &mut self,
        finalized: &str,
        finalized_samples: u64,
        segment_start: u64,
        window_start: u64,
        window_end: u64,
        hypothesis: &str,
    ) -> Option<InterimSnapshot> {
        let live_prefix = LivePrefixSnapshot::for_test(finalized, finalized_samples, None);
        self.try_next(
            &live_prefix,
            segment_start,
            window_start,
            window_end,
            hypothesis,
        )
        .unwrap_or(None)
    }

    /// `hypothesis` less a tail it repeats from the silence after speech, as
    /// `echo` defines one. Words of the active text it re-decodes carry their
    /// first-seen evidence; text shown before its window counts as words
    /// before it.
    pub(super) fn spoken<'hypothesis>(
        &self,
        live_prefix: &LivePrefixSnapshot,
        window_start: u64,
        hypothesis: &'hypothesis str,
        speech: SpeechBefore,
    ) -> Spoken<'hypothesis> {
        let coverage_end = live_prefix.coverage_end();
        let active_start = self
            .active_range
            .as_ref()
            .filter(|_| !self.active.is_empty())
            .map(|range| range.start);
        let earlier_active = active_start
            .filter(|start| *start < window_start && *start >= coverage_end)
            .map(|_| self.active.as_str());
        let before = [live_prefix.finalized()]
            .into_iter()
            .chain(live_prefix.pending_forced().map(|(text, _)| text))
            .chain(
                self.pending
                    .iter()
                    .filter(|accepted| accepted.range.start >= coverage_end)
                    .map(AcceptedHypothesis::text),
            )
            .chain(earlier_active)
            .flat_map(token_spans)
            .map(|(token, _, _)| token)
            .collect::<Vec<_>>();
        let before = &before[before.len().saturating_sub(MAX_REPEATED_RUN_WORDS)..];
        let seen = if active_start == Some(window_start) {
            let words = token_spans(hypothesis)
                .into_iter()
                .map(|(token, _, _)| normalized_token(token))
                .collect::<Vec<_>>();
            self.agreement.first_seen(&words)
        } else {
            Vec::new()
        };
        let end = self::spoken_end(hypothesis, before, &seen, window_start, speech);
        Spoken::new(hypothesis, end)
    }

    pub(super) fn try_next<'hypothesis>(
        &mut self,
        live_prefix: &LivePrefixSnapshot,
        segment_start: u64,
        window_start: u64,
        window_end: u64,
        hypothesis: impl Into<Spoken<'hypothesis>>,
    ) -> Result<Option<InterimSnapshot>, AcceptedHypothesisCapacity> {
        let spoken = hypothesis.into();
        let hypothesis = spoken.text();
        // A window that starts inside settled or pending forced text was
        // decoded before that final landed, so its words would show again.
        if window_start < live_prefix.text_end() {
            return Ok(None);
        }
        let coverage_end = live_prefix.coverage_end();
        self.pending
            .retain(|accepted| accepted.range.start >= coverage_end);
        if self
            .active_range
            .as_ref()
            .is_some_and(|range| range.start < coverage_end)
        {
            self.active.clear();
            self.active_range = None;
            self.window_start = None;
        }
        if self.window_start.is_some() && self.segment_start != segment_start {
            self.finish_active_region(coverage_end)?;
            self.window_start = None;
        }
        self.segment_start = segment_start;

        let (replacement, active_start) =
            if self.seed_anchored_suffix(live_prefix, window_start, window_end) {
                (with_anchored_suffix(&self.active, hypothesis), window_start)
            } else {
                match self.window_start {
                    Some(_) if self.active.is_empty() => (hypothesis.to_owned(), window_start),
                    Some(_)
                        if self
                            .active_range
                            .as_ref()
                            .is_some_and(|range| window_start >= range.end) =>
                    {
                        self.finish_active_region(coverage_end)?;
                        (hypothesis.to_owned(), window_start)
                    }
                    Some(previous_start) if window_start > previous_start => {
                        let Some(replacement) = rebase_sliding_window(&self.active, hypothesis)
                        else {
                            return Ok(None);
                        };
                        let active_start = self
                            .active_range
                            .as_ref()
                            .map_or(window_start, |range| range.start);
                        (replacement, active_start)
                    }
                    Some(_) | None => (hypothesis.to_owned(), window_start),
                }
            };
        if self.active.is_empty() {
            self.agreement = Agreement::default();
        }
        let Some(active) = self
            .agreement
            .revise(&self.active, spoken, &replacement, window_end)
        else {
            return Ok(None);
        };
        let agreed_end = self.agreement.agreed_end();
        self.active = active;
        self.active_range = Some(active_start..window_end);
        self.window_start = Some(window_start);

        let snapshot = compose(live_prefix, &self.pending, &self.active, agreed_end);
        if self.last.as_ref() == Some(&snapshot) {
            return Ok((!hypothesis.is_empty()).then_some(snapshot));
        }
        self.last = Some(snapshot.clone());
        Ok(Some(snapshot))
    }

    /// Recomposes the shown snapshot over `live_prefix` after final outcomes
    /// landed, without a new hypothesis. Text that starts before the live
    /// prefix's text end is hidden, since settled or pending forced text holds
    /// its words, but stays accepted for the skipped ranges that may need it.
    /// The anchored suffix a natural final left shows in its place until the
    /// next hypothesis seeds from it.
    pub(super) fn refresh(&mut self, live_prefix: &LivePrefixSnapshot) -> InterimSnapshot {
        let text_end = live_prefix.text_end();
        let pending = self
            .pending
            .iter()
            .filter(|accepted| accepted.range.start >= text_end)
            .collect::<Vec<_>>();
        let active_shown = !self.active.is_empty()
            && self
                .active_range
                .as_ref()
                .is_some_and(|range| range.start >= text_end);
        let (active, agreed_end) = if active_shown {
            (self.active.as_str(), self.agreement.agreed_end())
        } else {
            live_prefix
                .anchored()
                .filter(|_| {
                    pending.is_empty()
                        && live_prefix.pending_forced().is_none()
                        && self.seeded_through != Some(live_prefix.coverage_end())
                })
                .map_or(("", 0), |suffix| (suffix.text(), suffix.agreed_end()))
        };
        let snapshot = compose(live_prefix, pending, active, agreed_end);
        self.last = Some(snapshot.clone());
        snapshot
    }

    pub(super) fn accepted_hypotheses(&self, committed_samples: u64) -> Vec<AcceptedHypothesis> {
        let mut accepted = self
            .pending
            .iter()
            .filter(|hypothesis| hypothesis.range.end <= committed_samples)
            .cloned()
            .collect::<Vec<_>>();
        if !self.active.is_empty()
            && let Some(range) = &self.active_range
            && range.end <= committed_samples
        {
            accepted.push(AcceptedHypothesis::new(range.clone(), self.active.clone()));
        }
        accepted
    }

    pub(super) fn shown(&self) -> ShownHypotheses {
        ShownHypotheses {
            pending: self.pending.clone(),
            active: self
                .active_range
                .clone()
                .filter(|_| !self.active.is_empty())
                .map(|range| {
                    (
                        AcceptedHypothesis::new(range, self.active.clone()),
                        self.agreement.agreed_end(),
                    )
                }),
        }
    }

    /// Starts the active text over `window_start..window_end` from the live
    /// prefix's anchored suffix, keeping its agreed words agreed, when nothing
    /// else follows the live prefix and the suffix has not seeded it before.
    fn seed_anchored_suffix(
        &mut self,
        live_prefix: &LivePrefixSnapshot,
        window_start: u64,
        window_end: u64,
    ) -> bool {
        let coverage_end = live_prefix.coverage_end();
        let Some(suffix) = live_prefix.anchored() else {
            return false;
        };
        if !self.active.is_empty()
            || !self.pending.is_empty()
            || live_prefix.pending_forced().is_some()
            || self.seeded_through == Some(coverage_end)
        {
            return false;
        }
        self.seeded_through = Some(coverage_end);
        suffix.text().clone_into(&mut self.active);
        self.active_range = Some(window_start..window_end);
        self.window_start = Some(window_start);
        self.agreement = Agreement::seeded(suffix.text(), suffix.agreed_end());
        true
    }

    fn finish_active_region(
        &mut self,
        finalized_samples: u64,
    ) -> Result<(), AcceptedHypothesisCapacity> {
        let range = self.active_range.take();
        if !self.active.is_empty()
            && let Some(range) = range
            && range.start >= finalized_samples
        {
            if self.pending.len() + 1 >= MAX_PENDING_ACCEPTED_HYPOTHESES {
                self.active_range = Some(range);
                return Err(AcceptedHypothesisCapacity);
            }
            self.pending.push(AcceptedHypothesis::new(
                range,
                std::mem::take(&mut self.active),
            ));
        }
        self.active.clear();
        Ok(())
    }
}

fn rebase_sliding_window(previous: &str, current: &str) -> Option<String> {
    let previous_tokens = token_spans(previous);
    let current_tokens = token_spans(current);
    for overlap in (1..=previous_tokens.len().min(current_tokens.len())).rev() {
        let previous_start = previous_tokens.len() - overlap;
        if previous_tokens[previous_start..]
            .iter()
            .map(|(token, _, _)| *token)
            .zip(current_tokens[..overlap].iter().map(|(token, _, _)| *token))
            .all(|(previous, current)| equivalent_token(previous, current))
        {
            let mut rebased = previous[..previous_tokens[previous_start].1]
                .trim_end()
                .to_owned();
            append_transcript(&mut rebased, current);
            return Some(rebased);
        }
    }
    if previous_tokens.len() >= MIN_LEADING_REPLACEMENT_TOKENS
        && current_tokens.len() >= MIN_LEADING_REPLACEMENT_TOKENS
        && previous_tokens
            .iter()
            .zip(&current_tokens)
            .take(MIN_LEADING_REPLACEMENT_TOKENS)
            .all(|((previous, _, _), (current, _, _))| {
                previous.chars().any(char::is_alphanumeric) && equivalent_token(previous, current)
            })
    {
        return Some(current.to_owned());
    }
    None
}

/// Merges `hypothesis`, the first fast pass after a natural final, onto
/// `suffix`, the displayed words that final left after its last word: the
/// hypothesis replaces the suffix words it re-derives and follows the rest.
fn with_anchored_suffix(suffix: &str, hypothesis: &str) -> String {
    if let Some(rebased) = rebase_sliding_window(suffix, hypothesis) {
        return rebased;
    }
    if rederives(suffix, hypothesis) {
        return hypothesis.to_owned();
    }
    let mut text = suffix.to_owned();
    append_transcript(&mut text, hypothesis.trim_start());
    text
}

/// Whether the leading tokens of `hypothesis` align with every token of
/// `suffix`, changing at most `1 / REDERIVED_EDIT_DENOMINATOR` of them.
fn rederives(suffix: &str, hypothesis: &str) -> bool {
    let suffix = normalized_tokens(suffix);
    let suffix = suffix.iter().map(String::as_str).collect::<Vec<_>>();
    covering_prefix(&suffix, &normalized_tokens(hypothesis)).is_some_and(|(edits, length)| {
        length > 0 && edits * REDERIVED_EDIT_DENOMINATOR <= suffix.len().max(length)
    })
}

fn normalized_tokens(text: &str) -> Vec<String> {
    token_spans(text)
        .into_iter()
        .map(|(token, _, _)| normalized_token(token))
        .collect()
}

/// The snapshot of `live_prefix`, the `pending` hypotheses, and `active`,
/// whose first `agreed_end` bytes are agreed.
fn compose<'pending>(
    live_prefix: &LivePrefixSnapshot,
    pending: impl IntoIterator<Item = &'pending AcceptedHypothesis>,
    active: &str,
    agreed_end: usize,
) -> InterimSnapshot {
    let mut agreed = String::new();
    if let Some((pending_forced, _)) = live_prefix.pending_forced() {
        append_transcript(&mut agreed, pending_forced);
    }
    for accepted in pending {
        append_transcript(&mut agreed, accepted.text());
    }
    append_transcript(&mut agreed, active[..agreed_end].trim());
    let agreed = owned_piece(!live_prefix.finalized().is_empty(), &agreed);
    let tentative = owned_piece(
        !live_prefix.finalized().is_empty() || !agreed.is_empty(),
        &active[agreed_end..],
    );
    InterimSnapshot::new(live_prefix.finalized().to_owned(), agreed, tentative)
}

fn owned_piece(has_prefix: bool, piece: &str) -> String {
    if !has_prefix || piece.is_empty() || piece.starts_with(char::is_whitespace) {
        piece.to_owned()
    } else {
        format!(" {piece}")
    }
}

use crate::speech::engine::EnginePolicy;

/// Speech one spoken word takes at the least: 100 ms. Words decoded after a
/// point that less speech than this per word followed were not all said.
const MIN_WORD_SAMPLES: u64 = (EnginePolicy::SAMPLE_RATE / 10) as u64;
/// Words back from a tail at which the run it repeats may start.
pub(crate) const MAX_REPEATED_RUN_WORDS: usize = 32;

/// A hypothesis less any tail cut from it. A cut shows the decode heard audio
/// without speech past the last kept word, which is the continuation a
/// punctuated last word otherwise waits for.
#[derive(Clone, Copy, Debug)]
pub(in crate::speech::take) struct Spoken<'text> {
    text: &'text str,
    cut: bool,
}

impl<'text> Spoken<'text> {
    pub(crate) fn new(hypothesis: &'text str, end: usize) -> Self {
        Self {
            text: &hypothesis[..end],
            cut: end < hypothesis.len(),
        }
    }

    pub(in crate::speech::take) const fn text(self) -> &'text str {
        self.text
    }

    pub(crate) const fn cut(self) -> bool {
        self.cut
    }
}

impl<'text> From<&'text str> for Spoken<'text> {
    fn from(text: &'text str) -> Self {
        Self { text, cut: false }
    }
}

/// Byte end of `hypothesis` once a tail that no speech produced is cut.
///
/// `before` holds the words shown before the hypothesis, its last
/// `MAX_REPEATED_RUN_WORDS` at the most. `seen[i]` is the end of the window in
/// which an earlier hypothesis first decoded the hypothesis's word `i` at the
/// same place, for its leading such words; words past them were decoded from
/// the window that starts at `window_start`. A tail starts past those words,
/// which an earlier pass already heard, and one word repeats only the word
/// right before it, since a lone word often recurs in real speech. Shorter
/// cuts are tried after longer ones, so a whole repeated run leaves together.
pub(crate) fn spoken_end(
    hypothesis: &str,
    before: &[&str],
    seen: &[u64],
    window_start: u64,
    speech: SpeechBefore,
) -> usize {
    let spans = token_spans(hypothesis);
    let words = before
        .iter()
        .copied()
        .chain(spans.iter().map(|(token, _, _)| *token))
        .collect::<Vec<_>>();
    let since = seen.last().copied().unwrap_or(window_start);
    for split in seen.len()..spans.len() {
        let tail = spans.len() - split;
        let at = before.len() + split;
        let longest_run = if tail == 1 { 1 } else { MAX_REPEATED_RUN_WORDS };
        let repeats = (tail..=at.min(longest_run)).any(|run| {
            (0..tail).all(|index| equivalent_token(words[at - run + index], words[at + index]))
        });
        let unseen = u64::try_from(split - seen.len() + tail).unwrap_or(u64::MAX);
        if repeats && speech.after(since) < unseen.saturating_mul(MIN_WORD_SAMPLES) {
            return split.checked_sub(1).map_or(0, |last| spans[last].2);
        }
    }
    hypothesis.len()
}

use std::collections::VecDeque;

use crate::speech::take::agreement::matching_token_prefix_end;

/// Hypotheses that must carry a token at the same position before it is agreed.
const MIN_AGREEMENT_OBSERVATIONS: usize = 2;
/// Audio-end distance, half a second in samples, that must separate a token's
/// first and latest observation before it is agreed.
const MIN_AGREEMENT_SPREAD_SAMPLES: u64 = (EnginePolicy::SAMPLE_RATE / 2) as u64;
/// Token similarity that a hypothesis disputing agreed text must reach with a
/// recent hypothesis to avoid being held.
const OUTLIER_SIMILARITY: f64 = 0.35;
/// Recent hypotheses a disputing hypothesis is compared with.
const OUTLIER_HISTORY: usize = 5;
/// Leading tokens of each hypothesis that similarity reads.
const MAX_SIMILARITY_TOKENS: usize = 128;
/// Prefix lengths around the agreed token count searched for the end of the
/// hypothesis prefix that disputed agreed text covers.
const CUT_TOKEN_BAND: usize = 8;
const CUT_BAND_WIDTH: usize = CUT_TOKEN_BAND * 2 + 1;

#[derive(Debug)]
struct TokenEvidence {
    normalized: String,
    observations: usize,
    first_end: u64,
    latest_end: u64,
    awaits_continuation: bool,
}

impl TokenEvidence {
    const fn new(normalized: String, audio_end: u64, awaits_continuation: bool) -> Self {
        Self {
            normalized,
            observations: 1,
            first_end: audio_end,
            latest_end: audio_end,
            awaits_continuation,
        }
    }

    fn settled(&self) -> bool {
        !self.awaits_continuation
            && self.observations >= MIN_AGREEMENT_OBSERVATIONS
            && self.latest_end.saturating_sub(self.first_end) >= MIN_AGREEMENT_SPREAD_SAMPLES
    }
}

/// Evidence for each token position of the active text, of which the first
/// `agreed` are agreed and end at byte `agreed_end`.
#[derive(Debug, Default)]
pub(crate) struct Agreement {
    tokens: Vec<TokenEvidence>,
    agreed: usize,
    agreed_end: usize,
    recent: VecDeque<Vec<String>>,
    held: Option<Vec<String>>,
}

impl Agreement {
    /// Agreement over `active` whose first `agreed_end` bytes stay agreed, as
    /// words carried across a natural final that were agreed before it.
    pub(crate) fn seeded(active: &str, agreed_end: usize) -> Self {
        let tokens = token_spans(&active[..agreed_end])
            .into_iter()
            .map(|(token, _, _)| TokenEvidence::new(normalized_token(token), 0, false))
            .collect::<Vec<_>>();
        Self {
            agreed: tokens.len(),
            tokens,
            agreed_end,
            ..Self::default()
        }
    }

    pub(crate) const fn agreed_end(&self) -> usize {
        self.agreed_end
    }

    /// For each leading word of `words` that earlier hypotheses decoded at
    /// the same position, the window end of the first one that did.
    pub(crate) fn first_seen(&self, words: &[String]) -> Vec<u64> {
        self.tokens
            .iter()
            .zip(words)
            .take_while(|(token, word)| token.normalized == **word)
            .map(|(token, _)| token.first_end)
            .collect()
    }

    /// Revises `active`, whose agreed prefix this agreement tracks, with
    /// `replacement`, the hypothesis rebased onto `active` and decoded through
    /// sample `audio_end`. Returns the new active text, or `None` when the
    /// hypothesis is held as an outlier.
    ///
    /// Evidence starts after the agreed prefix, or after the aligned cut when
    /// the replacement disputes it, so a position always names the same place
    /// after agreed text. A hypothesis with a cut tail heard past its last
    /// word, so that word does not wait for a later hypothesis.
    pub(crate) fn revise(
        &mut self,
        active: &str,
        hypothesis: Spoken<'_>,
        replacement: &str,
        audio_end: u64,
    ) -> Option<String> {
        let agreed_text = &active[..self.agreed_end];
        let spans = token_spans(replacement);
        let prefix_end = matching_token_prefix_end(agreed_text, replacement);
        let extends = spans
            .iter()
            .take_while(|(_, _, end)| *end <= prefix_end)
            .count()
            == self.agreed;
        let similarity = similarity_tokens(hypothesis.text());
        match self.held.take() {
            Some(held) if similar(&similarity, &held) => self.remember(held),
            _ if !extends
                && !self
                    .recent
                    .iter()
                    .any(|recent| similar(&similarity, recent)) =>
            {
                self.held = Some(similarity);
                return None;
            }
            _ => {}
        }
        self.remember(similarity);

        let normalized = spans
            .iter()
            .map(|(token, _, _)| normalized_token(token))
            .collect::<Vec<_>>();
        let cut = if extends {
            self.agreed
        } else {
            aligned_cut(&self.tokens[..self.agreed], &normalized)
        };
        let rest_start = cut.checked_sub(1).map_or(0, |last| spans[last].2);
        let rest = &replacement[rest_start..];
        let mut text = agreed_text.to_owned();
        if !text.is_empty() && !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            text.push(' ');
        }
        let offset = text.len();
        text.push_str(rest);
        let punctuated_end = spans.last().is_some_and(|(token, _, _)| {
            token.ends_with(|character: char| !character.is_alphanumeric())
        });
        self.observe(
            &normalized[cut..],
            punctuated_end,
            hypothesis.cut(),
            audio_end,
        );
        let first = self.agreed;
        while self
            .tokens
            .get(self.agreed)
            .is_some_and(TokenEvidence::settled)
        {
            self.agreed += 1;
        }
        if self.agreed > first {
            self.agreed_end = offset + spans[cut + self.agreed - first - 1].2 - rest_start;
        }
        Some(text)
    }

    /// Records `tentative`, the hypothesis tokens after the cut, at the
    /// positions after agreed text; `punctuated_end` says whether the last of
    /// them ends in punctuation, and `continued` whether the decode heard
    /// past it.
    fn observe(
        &mut self,
        tentative: &[String],
        punctuated_end: bool,
        continued: bool,
        audio_end: u64,
    ) {
        let agreed = self.agreed;
        let end = agreed + tentative.len();
        self.tokens.truncate(end);
        for (position, normalized) in (agreed..).zip(tentative) {
            let waits = position + 1 == end && !continued;
            match self.tokens.get_mut(position) {
                Some(token) if token.normalized == *normalized => {
                    token.observations = token.observations.saturating_add(1);
                    token.latest_end = token.latest_end.max(audio_end);
                    token.awaits_continuation =
                        waits && (punctuated_end || token.awaits_continuation);
                }
                Some(token) => {
                    *token =
                        TokenEvidence::new(normalized.clone(), audio_end, waits && punctuated_end);
                }
                None => self.tokens.push(TokenEvidence::new(
                    normalized.clone(),
                    audio_end,
                    waits && punctuated_end,
                )),
            }
        }
    }

    fn remember(&mut self, tokens: Vec<String>) {
        if self.recent.len() == OUTLIER_HISTORY {
            self.recent.pop_front();
        }
        self.recent.push_back(tokens);
    }
}

fn similarity_tokens(hypothesis: &str) -> Vec<String> {
    token_spans(hypothesis)
        .into_iter()
        .take(MAX_SIMILARITY_TOKENS)
        .map(|(token, _, _)| normalized_token(token))
        .collect()
}

/// Whether twice the longest common token subsequence reaches
/// `OUTLIER_SIMILARITY` of both hypotheses' combined token count.
#[expect(
    clippy::cast_precision_loss,
    reason = "similarity reads at most MAX_SIMILARITY_TOKENS tokens per hypothesis"
)]
fn similar(left: &[String], right: &[String]) -> bool {
    let total = left.len() + right.len();
    total == 0 || (2 * common_subsequence(left, right)) as f64 >= OUTLIER_SIMILARITY * total as f64
}

fn common_subsequence(left: &[String], right: &[String]) -> usize {
    let mut previous = vec![0; right.len() + 1];
    let mut current = vec![0; right.len() + 1];
    for left_token in left {
        for (index, right_token) in right.iter().enumerate() {
            current[index + 1] = if left_token == right_token {
                previous[index] + 1
            } else {
                previous[index + 1].max(current[index])
            };
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

/// Length of the hypothesis prefix that disputed agreed text covers, or the
/// whole hypothesis when it ends before the band.
fn aligned_cut(agreed: &[TokenEvidence], hypothesis: &[String]) -> usize {
    let agreed = agreed
        .iter()
        .map(|token| token.normalized.as_str())
        .collect::<Vec<_>>();
    covering_prefix(&agreed, hypothesis).map_or(hypothesis.len(), |(_, length)| length)
}

/// Edit distance and length of the hypothesis prefix that covers `reference`:
/// the one within `CUT_TOKEN_BAND` of the reference token count with the
/// least banded edit distance to it, the longer on a tie, or `None` when the
/// hypothesis ends before the band.
pub(crate) fn covering_prefix(reference: &[&str], hypothesis: &[String]) -> Option<(usize, usize)> {
    // Column `offset` of the row for `row` reference tokens holds the distance
    // to the hypothesis prefix of `row + offset - CUT_TOKEN_BAND` tokens.
    let prefix = |row: usize, offset: usize| {
        (row + offset)
            .checked_sub(CUT_TOKEN_BAND)
            .filter(|length| *length <= hypothesis.len())
    };
    let mut previous = [usize::MAX; CUT_BAND_WIDTH];
    for (offset, cell) in previous.iter_mut().enumerate() {
        if let Some(length) = prefix(0, offset) {
            *cell = length;
        }
    }
    for (row, token) in (1..).zip(reference) {
        let mut current = [usize::MAX; CUT_BAND_WIDTH];
        for offset in 0..CUT_BAND_WIDTH {
            let Some(length) = prefix(row, offset) else {
                continue;
            };
            let deletion = previous
                .get(offset + 1)
                .map_or(usize::MAX, |cell| cell.saturating_add(1));
            let insertion = offset
                .checked_sub(1)
                .map_or(usize::MAX, |left| current[left].saturating_add(1));
            let substitution = length.checked_sub(1).map_or(usize::MAX, |last| {
                previous[offset].saturating_add(usize::from(*token != hypothesis[last]))
            });
            current[offset] = deletion.min(insertion).min(substitution);
        }
        previous = current;
    }
    (0..CUT_BAND_WIDTH)
        .filter_map(|offset| {
            prefix(reference.len(), offset).map(|length| (previous[offset], length))
        })
        .min_by(|left, right| left.0.cmp(&right.0).then(right.1.cmp(&left.1)))
}

#[cfg(test)]
mod echo_tests {
    use super::{MIN_WORD_SAMPLES, spoken_end};
    use crate::speech::segment::{HANGOVER_SAMPLES, SpeechBefore};

    const WINDOW_START: u64 = 0;
    const SPEECH_END: u64 = 88_000;

    fn spoken<'text>(
        hypothesis: &'text str,
        before: &[&str],
        seen: &[u64],
        speech_end: u64,
    ) -> &'text str {
        &hypothesis[..spoken_end(
            hypothesis,
            before,
            seen,
            WINDOW_START,
            SpeechBefore::for_test(speech_end),
        )]
    }

    #[test]
    fn s23_7_a_restarted_sentence_after_silence_is_cut_at_the_sentence_end() {
        let seen = [87_000; 7];
        assert_eq!(
            spoken(
                "I want you to create a plan. I want you to create",
                &[],
                &seen,
                SPEECH_END
            ),
            "I want you to create a plan."
        );
    }

    #[test]
    fn s23_7_a_repeat_the_speaker_says_after_the_words_it_repeats_stays() {
        let seen = [SPEECH_END - HANGOVER_SAMPLES - 5 * MIN_WORD_SAMPLES; 7];
        let hypothesis = "I want you to create a plan. I want you to create";
        assert_eq!(spoken(hypothesis, &[], &seen, SPEECH_END), hypothesis);
    }

    #[test]
    fn s23_7_a_word_repeated_after_silence_is_cut_and_one_said_twice_stays() {
        assert_eq!(
            spoken("create a plan. Plan.", &[], &[87_000; 3], SPEECH_END),
            "create a plan."
        );
        let said = SPEECH_END - HANGOVER_SAMPLES - MIN_WORD_SAMPLES;
        assert_eq!(
            spoken("create a plan. Plan.", &[], &[said; 3], SPEECH_END),
            "create a plan. Plan."
        );
    }

    #[test]
    fn s23_7_unseen_words_before_a_repeat_need_their_own_speech() {
        let seen = [80_000; 6];
        let hypothesis = "I want you to create a plan. I want you to create";
        assert_eq!(
            spoken(hypothesis, &[], &seen, 84_000),
            "I want you to create a plan."
        );
        let room = 80_000 + HANGOVER_SAMPLES + 6 * MIN_WORD_SAMPLES;
        assert_eq!(spoken(hypothesis, &[], &seen, room), hypothesis);
    }

    #[test]
    fn s23_7_a_hypothesis_that_only_repeats_the_shown_words_before_it_is_cut_whole() {
        let before = ["create", "a", "plan."];
        assert_eq!(spoken("a plan", &before, &[], HANGOVER_SAMPLES), "");
        assert_eq!(spoken("a plan", &before, &[], SPEECH_END), "a plan");
    }

    #[test]
    fn s23_7_a_word_an_earlier_pass_already_decoded_at_its_place_is_never_cut() {
        let before = ["Can", "you", "check", "whether", "it", "runs?"];
        let hypothesis = "Thank you.";
        assert_eq!(
            spoken(hypothesis, &before, &[87_000; 2], SPEECH_END),
            hypothesis,
            "both words were heard by the earlier pass, so neither came from the silence"
        );
    }

    #[test]
    fn s23_7_one_word_repeats_only_the_word_right_before_it() {
        let before = ["Can", "you", "check", "whether", "it", "runs?"];
        assert_eq!(
            spoken("Thank you.", &before, &[87_000], SPEECH_END),
            "Thank you.",
            "an earlier you several words back is not this word's echo"
        );
        assert_eq!(
            spoken("Thank thank", &before, &[87_000], SPEECH_END),
            "Thank"
        );
    }

    #[test]
    fn s23_7_bye_and_a_bare_you_after_a_sentence_are_never_cut_even_without_speech() {
        let before = ["Can", "you", "check", "the", "gateway?"];
        for hypothesis in ["Bye.", "you"] {
            assert_eq!(
                spoken(hypothesis, &before, &[], HANGOVER_SAMPLES),
                hypothesis,
                "{hypothesis} repeats no word right before it"
            );
        }
        assert_eq!(
            spoken("gateway", &before, &[], HANGOVER_SAMPLES),
            "",
            "with no speech heard, a word that repeats the one before it is cut"
        );
    }

    #[test]
    fn s23_7_a_tail_that_repeats_nothing_is_kept_after_silence() {
        let seen = [80_000; 4];
        assert_eq!(
            spoken("ask not what you", &[], &seen, 80_000),
            "ask not what you"
        );
    }
}

#[cfg(test)]
#[path = "window/commit-tests.rs"]
mod commit_tests;

#[cfg(test)]
#[path = "window/live_prefix-tests.rs"]
mod live_prefix_tests;

#[cfg(test)]
#[path = "window-tests.rs"]
mod tests;

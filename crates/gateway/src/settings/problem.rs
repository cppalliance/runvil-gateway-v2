//! The problems the settings checks find, each with the
//! setting it is about, for the structured list of a refusal.
//!
//! A problem's [`Place`] is a path from the top of the document: keys, and
//! places in a list, an entry at its place in the list as sent (the checks
//! that run after entries were dropped map their places back with
//! [`Kept`]). In an answer it becomes a JSON Pointer (RFC 6901) into the
//! request body as sent ([`Place::pointer`]). A problem no check can tie
//! to a field, and every problem of a request that sent no body, gets the
//! empty pointer `""`. `hint` is a sentence
//! on how to fix it, set only where a check knows one.

use crate::http::error::ErrorItem;
use std::collections::BTreeMap;
/// One step of a [`Place`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// A key of a table.
    Key(String),
    /// A place in a list, from 0.
    Index(usize),
}

/// Where in the document a problem is; empty for the document as a whole.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Place(Vec<Step>);

impl Place {
    /// The document as a whole.
    pub(in crate::settings) fn whole() -> Self {
        Self::default()
    }

    /// The keys `path`, from the top.
    pub(in crate::settings) fn key(path: &[&str]) -> Self {
        Self(
            path.iter()
                .map(|key| Step::Key((*key).to_owned()))
                .collect(),
        )
    }

    /// The setting `name`, `<section>.<key>` with the section's own dots
    /// (only for names the spec gives, never entry labels).
    pub(in crate::settings) fn setting(name: &str) -> Self {
        Self(
            name.split('.')
                .map(|key| Step::Key(key.to_owned()))
                .collect(),
        )
    }

    /// The entry at `index` (from 0, as sent) of the list `list`.
    pub(in crate::settings) fn item(list: &str, index: usize) -> Self {
        Self(vec![Step::Key(list.to_owned()), Step::Index(index)])
    }

    /// The key `key` inside this place.
    pub(in crate::settings) fn then(mut self, key: &str) -> Self {
        self.0.push(Step::Key(key.to_owned()));
        self
    }

    /// The place `index` (from 0) of the list at this place.
    pub(in crate::settings) fn at(mut self, index: usize) -> Self {
        self.0.push(Step::Index(index));
        self
    }

    /// Whether it is the document as a whole.
    fn is_whole(&self) -> bool {
        self.0.is_empty()
    }

    /// The JSON Pointer to this place when the document was sent at `base`
    /// in the request body; `""` with no body (`None`) or for the document
    /// as a whole.
    pub(in crate::settings) fn pointer(&self, base: Option<&str>) -> String {
        let Some(base) = base.filter(|_| !self.is_whole()) else {
            return String::new();
        };
        let mut pointer = base.to_owned();
        for step in &self.0 {
            let part = match step {
                Step::Key(key) => key.replace('~', "~0").replace('/', "~1"),
                Step::Index(index) => index.to_string(),
            };
            pointer.push('/');
            pointer.push_str(&part);
        }
        pointer
    }
}

/// Where each entry the schema check kept was in its list as sent: the
/// checks that run after it see only the entries kept, so an entry's place
/// among them is mapped back to its place as sent.
#[derive(Debug, Clone, Default)]
pub(in crate::settings) struct Kept(BTreeMap<String, Vec<usize>>);

impl Kept {
    /// Notes that the entry at `sent` of the list `list` was kept, after
    /// those noted before.
    pub(in crate::settings) fn keep(&mut self, list: &str, sent: usize) {
        self.0.entry(list.to_owned()).or_default().push(sent);
    }

    /// The place of the entry at `index` among those kept of `list` (itself
    /// when nothing was noted for the list).
    pub(in crate::settings) fn item(&self, list: &str, index: usize) -> Place {
        let sent = self
            .0
            .get(list)
            .and_then(|kept| kept.get(index))
            .copied()
            .unwrap_or(index);
        Place::item(list, sent)
    }
}

/// One problem: its message as the spec gives it, where it is, and how to
/// fix it when a check knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    /// The message.
    pub(crate) message: String,
    /// Where it is.
    pub(crate) place: Place,
    /// One sentence on how to fix it.
    pub(crate) hint: Option<&'static str>,
}

impl Problem {
    /// The problem `message` at `place`.
    pub(in crate::settings) fn at(place: Place, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            place,
            hint: None,
        }
    }

    /// The same problem with `hint`.
    pub(in crate::settings) fn hinted(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }
}

/// Every problem found, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Problems(Vec<Problem>);

impl Problems {
    /// Each problem's message, written again through `write`.
    pub(in crate::settings) fn rewrite(&mut self, write: impl Fn(&str) -> String) {
        for problem in &mut self.0 {
            problem.message = write(&problem.message);
        }
    }

    /// Adds `message`, about the document as a whole.
    pub(in crate::settings) fn push(&mut self, message: impl Into<String>) {
        self.0.push(Problem::at(Place::whole(), message));
    }

    /// Adds `message` at `place`.
    pub(in crate::settings) fn at(&mut self, place: Place, message: impl Into<String>) {
        self.0.push(Problem::at(place, message));
    }

    /// Adds `problem`.
    pub(in crate::settings) fn add(&mut self, problem: Problem) {
        self.0.push(problem);
    }

    /// Whether there are none.
    pub(in crate::settings) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many there are.
    pub(in crate::settings) fn len(&self) -> usize {
        self.0.len()
    }

    /// The messages, in order.
    pub(in crate::settings) fn messages(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|problem| problem.message.clone())
            .collect()
    }

    /// The messages joined as S-2.4's message joins them.
    pub(in crate::settings) fn joined(&self) -> String {
        self.messages().join("; ")
    }

    /// Keeps only the problems `keep` says.
    pub(in crate::settings) fn retain(&mut self, keep: impl FnMut(&Problem) -> bool) {
        self.0.retain(keep);
    }

    /// A message found twice is kept once, at its first place, taking the
    /// place a later copy gives when the first has none.
    pub(in crate::settings) fn dedupe(&mut self) {
        let mut kept: Vec<Problem> = Vec::with_capacity(self.0.len());
        for problem in std::mem::take(&mut self.0) {
            match kept.iter_mut().find(|had| had.message == problem.message) {
                Some(had) => {
                    if had.place.is_whole() {
                        had.place = problem.place;
                    }
                    had.hint = had.hint.or(problem.hint);
                }
                None => kept.push(problem),
            }
        }
        self.0 = kept;
    }

    /// The structured list, with pointers into the document as
    /// sent at `base` in the body, or all `""` with no body.
    pub(in crate::settings) fn listed(&self, base: Option<&str>) -> Vec<ErrorItem> {
        self.0
            .iter()
            .map(|problem| {
                ErrorItem::new(
                    problem.place.pointer(base),
                    problem.message.clone(),
                    problem.hint,
                )
            })
            .collect()
    }
}

impl From<Vec<String>> for Problems {
    fn from(messages: Vec<String>) -> Self {
        let mut problems = Self::default();
        problems.extend(messages);
        problems
    }
}

impl Extend<String> for Problems {
    fn extend<T: IntoIterator<Item = String>>(&mut self, messages: T) {
        for message in messages {
            self.push(message);
        }
    }
}

impl Extend<Problem> for Problems {
    fn extend<T: IntoIterator<Item = Problem>>(&mut self, problems: T) {
        self.0.extend(problems);
    }
}

impl IntoIterator for Problems {
    type Item = Problem;
    type IntoIter = std::vec::IntoIter<Problem>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// A refusal's joined message and its structured list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    /// The joined message.
    pub(crate) message: String,
    /// The list.
    pub(crate) errors: Vec<ErrorItem>,
}

#[cfg(test)]
#[path = "problem-tests.rs"]
mod tests;

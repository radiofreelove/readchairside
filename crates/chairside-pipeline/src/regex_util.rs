//! Panic-free, `unwrap`/`expect`-free compiled regex helpers using `std::sync::LazyLock`.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::{Captures, Match, Regex};

/// Lazily compiled regex handle storing `Option<Regex>` so production code contains zero
/// `unwrap` or `expect` calls while unit tests assert every static regex compiled cleanly.
pub type CompiledRegex = LazyLock<Option<Regex>>;

/// Declares a static [`CompiledRegex`] without `unwrap` or `expect`.
macro_rules! define_regex {
    ($vis:vis $name:ident, $pattern:expr) => {
        $vis static $name: $crate::regex_util::CompiledRegex =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).ok());
    };
}

pub(crate) use define_regex;

/// Returns `true` if `re` compiled and matches `haystack`.
#[inline]
#[must_use]
pub fn re_is_match(re: &CompiledRegex, haystack: &str) -> bool {
    re.as_ref()
        .is_some_and(|compiled| compiled.is_match(haystack))
}

/// Collects all non-overlapping matches of `re` in `haystack`.
#[inline]
#[must_use]
pub fn re_find_all<'h>(re: &CompiledRegex, haystack: &'h str) -> Vec<Match<'h>> {
    match re.as_ref() {
        Some(compiled) => compiled.find_iter(haystack).collect(),
        None => Vec::new(),
    }
}

/// Collects all non-overlapping capture groups of `re` in `haystack`.
#[inline]
#[must_use]
pub fn re_captures_all<'h>(re: &CompiledRegex, haystack: &'h str) -> Vec<Captures<'h>> {
    match re.as_ref() {
        Some(compiled) => compiled.captures_iter(haystack).collect(),
        None => Vec::new(),
    }
}

/// Returns the first capture match of `re` in `haystack`, if any.
#[inline]
#[must_use]
pub fn re_captures_first<'h>(re: &CompiledRegex, haystack: &'h str) -> Option<Captures<'h>> {
    re.as_ref().and_then(|compiled| compiled.captures(haystack))
}

/// Replaces all non-overlapping matches of `re` in `haystack` using `rep`.
#[inline]
#[must_use]
pub fn re_replace_all<'h>(re: &CompiledRegex, haystack: &'h str, rep: &str) -> Cow<'h, str> {
    match re.as_ref() {
        Some(compiled) => compiled.replace_all(haystack, rep),
        None => Cow::Borrowed(haystack),
    }
}

/// Replaces all non-overlapping matches of `re` in `haystack` with dynamic closure output.
#[inline]
#[must_use]
pub fn re_replace_all_with<'h, F>(
    re: &CompiledRegex,
    haystack: &'h str,
    mut replacer: F,
) -> Cow<'h, str>
where
    F: FnMut(&Captures<'_>) -> String,
{
    match re.as_ref() {
        Some(compiled) => compiled.replace_all(haystack, |caps: &Captures<'_>| replacer(caps)),
        None => Cow::Borrowed(haystack),
    }
}

use std::cmp::Ordering;

/// Natural human sort order so `page2.jpg` comes before `page10.jpg`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = 0usize;
    let mut bi = 0usize;
    let ab = a.as_bytes();
    let bb = b.as_bytes();

    while ai < ab.len() && bi < bb.len() {
        let ac = ab[ai];
        let bc = bb[bi];

        if ac.is_ascii_digit() && bc.is_ascii_digit() {
            let mut a_end = ai;
            while a_end < ab.len() && ab[a_end].is_ascii_digit() {
                a_end += 1;
            }
            let mut b_end = bi;
            while b_end < bb.len() && bb[b_end].is_ascii_digit() {
                b_end += 1;
            }
            let a_digits = trim_leading_zeros(&ab[ai..a_end]);
            let b_digits = trim_leading_zeros(&bb[bi..b_end]);

            match a_digits.len().cmp(&b_digits.len()) {
                Ordering::Equal => match a_digits.cmp(b_digits) {
                    Ordering::Equal => {
                        // Prefer fewer leading zeros when values tie (`2` before `02`).
                        let len_cmp = (a_end - ai).cmp(&(b_end - bi));
                        if len_cmp != Ordering::Equal {
                            return len_cmp;
                        }
                    }
                    ord => return ord,
                },
                ord => return ord,
            }
            ai = a_end;
            bi = b_end;
        } else {
            let al = ac.to_ascii_lowercase();
            let bl = bc.to_ascii_lowercase();
            match al.cmp(&bl) {
                Ordering::Equal => {
                    ai += 1;
                    bi += 1;
                }
                ord => return ord,
            }
        }
    }

    ai.cmp(&bi)
        .then_with(|| ab.len().cmp(&bb.len()))
        .then_with(|| a.cmp(b))
}

fn trim_leading_zeros(bytes: &[u8]) -> &[u8] {
    let first_non_zero = bytes.iter().position(|&b| b != b'0').unwrap_or(bytes.len());
    &bytes[first_non_zero..]
}

// ---------------------------------------------------------------------------
// Locale-aware natural collation (issue #845): "Tigers (1)" < "Tigers (2)" <
// "Tigers (10)" instead of lexicographic order.
// ---------------------------------------------------------------------------

use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{AlternateHandling, CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};
use icu_locale_core::Locale;

/// Parse a POSIX locale tag (e.g. `de_DE.UTF-8`, `fr_FR.UTF-8@euro`, `C.UTF-8`)
/// into an [`icu_locale_core::Locale`].
///
/// POSIX tags follow the grammar `language[_territory][.codeset][@modifier]`.
/// The `@modifier` is stripped first (it may contain dots), then the
/// `.codeset`. `C` and `POSIX` map to [`Locale::UNKNOWN`] (the root locale),
/// which stops any fallback chain.
///
/// Returns `None` for empty or whitespace-only tags, malformed `@modifier`
/// (empty, or containing another `@`, e.g. `invalid@@@`), or tags ICU4X
/// cannot parse. Underscores are normalized to `-` because ICU4X 2.x's BCP 47
/// parser rejects POSIX-style `_`.
pub fn parse_posix_locale(raw: &str) -> Option<Locale> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Strip the `@modifier` first.
    let base = if let Some(at) = trimmed.find('@') {
        let modifier = &trimmed[at + 1..];
        // A POSIX modifier must be present and must not contain another `@`.
        if modifier.is_empty() || modifier.contains('@') {
            return None;
        }
        &trimmed[..at]
    } else {
        trimmed
    };

    // Strip the `.codeset`.
    let base = match base.find('.') {
        Some(dot) => &base[..dot],
        None => base,
    };

    if base.is_empty() {
        return None;
    }
    if base == "C" || base == "POSIX" {
        return Some(Locale::UNKNOWN);
    }

    // ICU4X 2.x's BCP 47 parser rejects POSIX underscores.
    let normalized = base.replace('_', "-");
    Locale::try_from_str(&normalized).ok()
}

/// Parse a BCP 47 tag (the form [`sys_locale::get_locale`] returns).
///
/// Tries the tag as-is first, keeping BCP 47 extensions like `-u-kf-upper`
/// intact; if that fails (e.g. `de_DE`), retries with `_` normalized to `-`.
/// Returns `None` for empty/whitespace-only or unparseable tags.
pub fn parse_bcp47_tag(tag: &str) -> Option<Locale> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(locale) = Locale::try_from_str(trimmed) {
        return Some(locale);
    }
    Locale::try_from_str(&trimmed.replace('_', "-")).ok()
}

/// Resolve the system locale as an [`icu_locale_core::Locale`].
///
/// On Unix, `LC_ALL` then `LC_COLLATE` are consulted. The first value that
/// parses as a POSIX tag (including `C`/`POSIX`, which map to
/// [`Locale::UNKNOWN`]) is authoritative and stops the fallback chain;
/// empty, whitespace-only, or invalid values fall through to the next
/// variable. If neither resolves, [`sys_locale::get_locale`] is queried and
/// its tag parsed as BCP 47. If nothing resolves, [`Locale::UNKNOWN`] is
/// returned.
pub fn resolve_system_locale() -> Locale {
    resolve_system_locale_inner().unwrap_or(Locale::UNKNOWN)
}

/// Pure precedence logic for [`resolve_system_locale`]: the first POSIX-
/// parseable `LC_ALL` / `LC_COLLATE` value wins (including `C`/`POSIX`,
/// which parse to [`Locale::UNKNOWN`] and stop the chain); empty,
/// whitespace-only, or invalid values fall through; otherwise the BCP 47
/// system locale is used.
fn resolve_locale_from_sources(
    lc_all: Option<&str>,
    lc_collate: Option<&str>,
    system_locale: Option<&str>,
) -> Option<Locale> {
    [lc_all, lc_collate]
        .into_iter()
        .flatten()
        .find_map(parse_posix_locale)
        .or_else(|| system_locale.and_then(parse_bcp47_tag))
}

fn resolve_system_locale_inner() -> Option<Locale> {
    // Unix: POSIX-style environment variables take precedence. Missing vars
    // (and non-UTF-8 values) become `None`; empty, whitespace-only, or
    // invalid values parse to `None` inside the helper and fall through.
    #[cfg(unix)]
    let lc_all = std::env::var("LC_ALL").ok();
    #[cfg(not(unix))]
    let lc_all: Option<String> = None;

    #[cfg(unix)]
    let lc_collate = std::env::var("LC_COLLATE").ok();
    #[cfg(not(unix))]
    let lc_collate: Option<String> = None;

    resolve_locale_from_sources(
        lc_all.as_deref(),
        lc_collate.as_deref(),
        sys_locale::get_locale().as_deref(),
    )
}

/// A reusable, locale-aware natural collator for filename sorting.
///
/// Wraps an ICU4X [`CollatorBorrowed<'static>`] built from compiled data with
/// numeric ordering enabled, tertiary strength, and non-ignorable variable
/// handling, so that `file2.txt` sorts before `file10.txt` and
/// `Tigers (1)` before `Tigers (10)` (issue #845).
///
/// Build one collator per locale and reuse it for many comparisons; building
/// loads collation tables. The collator is `Send + Sync` (it borrows static
/// compiled data), so it can be shared across threads or wrapped in an `Arc`.
pub struct NaturalCollator {
    collator: CollatorBorrowed<'static>,
    locale: Locale,
}

impl NaturalCollator {
    /// Build a collator for the system locale (see [`resolve_system_locale`]).
    pub fn from_system_locale() -> Self {
        Self::from_locale(resolve_system_locale())
    }

    /// Build a collator for `locale`.
    ///
    /// Numeric ordering is forced on regardless of the locale. If building
    /// the collator for `locale` fails (e.g. the locale has no CLDR
    /// collation data), it is retried once with root (`und`) preferences;
    /// [`Self::locale`] then still reports the requested locale while the
    /// collator sorts with root rules.
    pub fn from_locale(locale: Locale) -> Self {
        let mut prefs = CollatorPreferences::from(&locale);
        // Numeric ordering on: digit runs compare by numeric value.
        prefs.numeric_ordering = Some(CollationNumericOrdering::True);

        let mut options = CollatorOptions::default();
        // Set explicitly rather than relying on locale defaults: this avoids
        // ICU4X's shifted alternate-handling quirks (and the Thai default).
        options.strength = Some(Strength::Tertiary);
        options.alternate_handling = Some(AlternateHandling::NonIgnorable);

        // `CollatorOptions` is `Copy`, so it survives the failed first attempt.
        let collator = match Collator::try_new(prefs, options) {
            Ok(collator) => collator,
            Err(_) => {
                let mut root_prefs = CollatorPreferences::default();
                root_prefs.numeric_ordering = Some(CollationNumericOrdering::True);
                Collator::try_new(root_prefs, options)
                    .expect("failed to build root-locale collator from compiled data")
            }
        };

        Self { collator, locale }
    }

    /// The locale this collator was requested for.
    ///
    /// If the requested locale had no collation data and the root fallback
    /// in [`Self::from_locale`] was used, this still reports the requested
    /// locale.
    pub fn locale(&self) -> &Locale {
        &self.locale
    }

    /// Compare two strings with locale-aware natural (numeric) ordering.
    ///
    /// Collation ties between different strings (e.g. `é` vs `e\u{0301}`)
    /// are broken by raw UTF-8 byte order, making this a strict total order:
    /// `Equal` iff `a == b`.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        self.collator.compare(a, b).then_with(|| a.cmp(b))
    }

    /// Like [`Self::compare`], but for possibly non-UTF-8 byte slices (e.g.
    /// from an `OsStr` on Unix).
    ///
    /// Both slices are decoded with [`String::from_utf8_lossy`] and the lossy
    /// strings collated; any remaining tie — including two different invalid
    /// byte sequences that map to the same replacement characters — is broken
    /// by raw byte order. This keeps the result a strict total order across
    /// valid and invalid inputs alike.
    pub fn compare_utf8(&self, a: &[u8], b: &[u8]) -> Ordering {
        let a_lossy = String::from_utf8_lossy(a);
        let b_lossy = String::from_utf8_lossy(b);
        self.compare(&a_lossy, &b_lossy).then_with(|| a.cmp(b))
    }

    /// Sort `items` in place using [`Self::compare`].
    pub fn sort_strs(&self, items: &mut [String]) {
        items.sort_by(|a, b| self.compare(a, b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_numeric_suffixes_naturally() {
        let mut names = vec!["page10.jpg", "page2.jpg", "page1.jpg", "page20.jpg"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec!["page1.jpg", "page2.jpg", "page10.jpg", "page20.jpg"]
        );
    }

    #[test]
    fn prefers_fewer_leading_zeros_on_numeric_tie() {
        assert_eq!(natural_cmp("2", "02"), Ordering::Less);
        assert_eq!(natural_cmp("02", "2"), Ordering::Greater);
        assert_eq!(natural_cmp("page2.png", "page02.png"), Ordering::Less);
        assert_eq!(natural_cmp("00", "000"), Ordering::Less);
    }

    #[test]
    fn compares_ascii_letters_case_insensitively() {
        assert_eq!(natural_cmp("Chapter1", "chapter2"), Ordering::Less);
        assert_eq!(natural_cmp("chapter10", "Chapter2"), Ordering::Greater);
    }

    #[test]
    fn orders_shorter_prefix_first() {
        assert_eq!(natural_cmp("page", "page1"), Ordering::Less);
        assert_eq!(natural_cmp("page1", "page"), Ordering::Greater);
        assert_eq!(natural_cmp("", "a"), Ordering::Less);
    }

    #[test]
    fn sorts_multi_segment_version_strings() {
        let mut versions = vec![
            "v1.10.2", "v1.2.10", "v1.2.2", "v1.10.1", "v2.0.0", "v1.2.1",
        ];
        versions.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            versions,
            vec![
                "v1.2.1", "v1.2.2", "v1.2.10", "v1.10.1", "v1.10.2", "v2.0.0",
            ]
        );
    }

    #[test]
    fn breaks_exact_case_folded_ties_by_byte_order() {
        assert_eq!(natural_cmp("Page1.jpg", "page1.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("page1.jpg", "Page1.jpg"), Ordering::Greater);
        assert_eq!(natural_cmp("page1.jpg", "page1.jpg"), Ordering::Equal);
    }

    // --- NaturalCollator (locale-aware natural sort, issue #845) ---

    #[test]
    fn natural_collator_sorts_numeric_runs_naturally() {
        let collator = NaturalCollator::from_locale(Locale::UNKNOWN);
        let mut names: Vec<String> = ["1.txt", "11.txt", "2.txt", "10.txt", "0.txt"]
            .into_iter()
            .map(String::from)
            .collect();
        collator.sort_strs(&mut names);
        assert_eq!(names, ["0.txt", "1.txt", "2.txt", "10.txt", "11.txt"]);

        // GitHub issue #845: numeric runs inside a shared prefix.
        let mut tigers: Vec<String> = (1..=10).map(|i| format!("Tigers ({i})")).collect();
        tigers.reverse();
        collator.sort_strs(&mut tigers);
        assert_eq!(
            tigers,
            (1..=10)
                .map(|i| format!("Tigers ({i})"))
                .collect::<Vec<String>>()
        );
    }

    #[test]
    fn natural_collator_handles_multiple_digit_runs() {
        let collator = NaturalCollator::from_locale(Locale::UNKNOWN);
        let mut items = vec!["a2b10", "a2b2", "a10b1", "a1b20"];
        items.sort_by(|a, b| collator.compare(a, b));
        assert_eq!(items, ["a1b20", "a2b2", "a2b10", "a10b1"]);
    }

    #[test]
    fn natural_collator_is_antisymmetric_for_leading_zeros() {
        let collator = NaturalCollator::from_locale(Locale::UNKNOWN);
        let forward = collator.compare("file01.txt", "file1.txt");
        let backward = collator.compare("file1.txt", "file01.txt");
        assert_eq!(forward, backward.reverse());
        assert_ne!(forward, Ordering::Equal);

        // Sorting either starting order yields the same result.
        let mut asc: Vec<String> = vec!["file01.txt".into(), "file1.txt".into()];
        asc.sort_by(|a, b| collator.compare(a, b));
        let mut desc: Vec<String> = vec!["file1.txt".into(), "file01.txt".into()];
        desc.sort_by(|a, b| collator.compare(a, b));
        assert_eq!(asc, desc);
    }

    #[test]
    fn natural_collator_uses_locale_tailoring() {
        let de = NaturalCollator::from_locale(Locale::try_from_str("de-DE").unwrap());
        let sv = NaturalCollator::from_locale(Locale::try_from_str("sv-SE").unwrap());
        // German tailoring treats ä as a variant of a, so it sorts before z.
        assert_eq!(de.compare("\u{e4}", "z"), Ordering::Less);
        // Swedish tailoring places ä after z (end of the Swedish alphabet).
        assert_eq!(sv.compare("\u{e4}", "z"), Ordering::Greater);
        // The two collators disagree on this pair: the locale is actually used.
        assert_ne!(de.compare("\u{e4}", "z"), sv.compare("\u{e4}", "z"));
    }

    #[test]
    fn parse_posix_locale_normalizes_posix_tags() {
        assert_eq!(
            parse_posix_locale("de_DE.UTF-8"),
            Some(Locale::try_from_str("de-DE").unwrap())
        );
        assert_eq!(
            parse_posix_locale("fr_FR.UTF-8@euro"),
            Some(Locale::try_from_str("fr-FR").unwrap())
        );
        assert_eq!(parse_posix_locale("C"), Some(Locale::UNKNOWN));
        assert_eq!(parse_posix_locale("POSIX"), Some(Locale::UNKNOWN));
        assert_eq!(parse_posix_locale("C.UTF-8"), Some(Locale::UNKNOWN));
        assert_eq!(parse_posix_locale(""), None);
        assert_eq!(parse_posix_locale("   "), None);
        // `invalid@@@`: the modifier after the first `@` is `@@`, which is malformed.
        assert_eq!(parse_posix_locale("invalid@@@"), None);
        // Empty base after codeset/modifier stripping.
        assert_eq!(parse_posix_locale(".UTF-8"), None);
        assert_eq!(parse_posix_locale("@"), None);
    }

    #[test]
    fn parse_bcp47_tag_accepts_dashes_and_underscores() {
        assert_eq!(
            parse_bcp47_tag("en-US"),
            Some(Locale::try_from_str("en-US").unwrap())
        );
        assert_eq!(
            parse_bcp47_tag("de_DE"),
            Some(Locale::try_from_str("de-DE").unwrap())
        );
        // BCP 47 extensions survive untouched.
        assert_eq!(
            parse_bcp47_tag("en-US-u-kf-upper"),
            Some(Locale::try_from_str("en-US-u-kf-upper").unwrap())
        );
        assert_eq!(parse_bcp47_tag(""), None);
        assert_eq!(parse_bcp47_tag("   "), None);
    }

    #[test]
    fn bcp47_extension_survives_and_affects_collation() {
        let locale = Locale::try_from_str("en-US-u-kf-upper").unwrap();
        // The `-u-kf-upper` extension round-trips. (`Locale` has no Display;
        // its Debug impl writes the canonical BCP 47 form.)
        assert_eq!(format!("{locale:?}"), "en-US-u-kf-upper");
        // kf-upper sorts uppercase before lowercase.
        let collator = NaturalCollator::from_locale(locale);
        assert_eq!(collator.compare("A", "a"), Ordering::Less);
    }

    #[test]
    fn resolve_system_locale_and_from_system_locale_work() {
        // No env mutation (tests run in parallel threads); just exercise the path.
        let locale = resolve_system_locale();
        assert!(!format!("{locale:?}").is_empty());
        let collator = NaturalCollator::from_system_locale();
        // Numeric ordering is forced on regardless of the resolved locale.
        assert_eq!(collator.compare("file2.txt", "file10.txt"), Ordering::Less);
    }

    #[test]
    fn resolve_locale_precedence_and_fallthrough() {
        // Valid LC_ALL wins over valid LC_COLLATE and the sys locale.
        assert_eq!(
            resolve_locale_from_sources(Some("de_DE.UTF-8"), Some("fr_FR.UTF-8"), Some("sv-SE")),
            Some(Locale::try_from_str("de-DE").unwrap())
        );

        // Empty and whitespace-only LC_ALL fall through to LC_COLLATE.
        assert_eq!(
            resolve_locale_from_sources(Some(""), Some("fr_FR.UTF-8"), Some("sv-SE")),
            Some(Locale::try_from_str("fr-FR").unwrap())
        );
        assert_eq!(
            resolve_locale_from_sources(Some("   "), Some("fr_FR.UTF-8"), Some("sv-SE")),
            Some(Locale::try_from_str("fr-FR").unwrap())
        );

        // Invalid LC_ALL falls through to LC_COLLATE.
        assert_eq!(
            resolve_locale_from_sources(
                Some("invalid@@@"),
                Some("fr_FR.UTF-8@euro"),
                Some("sv-SE")
            ),
            Some(Locale::try_from_str("fr-FR").unwrap())
        );

        // C/POSIX stop the chain with Locale::UNKNOWN instead of falling
        // through to LC_COLLATE or the sys locale.
        for c in ["C", "POSIX", "C.UTF-8"] {
            assert_eq!(
                resolve_locale_from_sources(Some(c), Some("fr_FR.UTF-8"), Some("sv-SE")),
                Some(Locale::UNKNOWN),
                "LC_ALL = {c:?} must win with Locale::UNKNOWN"
            );
        }

        // Both env vars None -> the sys locale is used, extensions retained.
        assert_eq!(
            resolve_locale_from_sources(None, None, Some("en-US-u-kf-upper")),
            Some(Locale::try_from_str("en-US-u-kf-upper").unwrap())
        );

        // Nothing resolves: no env values (or only invalid ones) and no sys locale.
        assert_eq!(resolve_locale_from_sources(None, None, None), None);
        assert_eq!(
            resolve_locale_from_sources(Some("   "), Some("invalid@@@"), None),
            None
        );
    }

    #[test]
    fn compare_utf8_is_total_order_over_invalid_bytes() {
        let collator = NaturalCollator::from_locale(Locale::UNKNOWN);
        // Valid UTF-8 goes through collation.
        assert_eq!(
            collator.compare_utf8(b"file2.txt", b"file10.txt"),
            Ordering::Less
        );
        // Identical invalid bytes are Equal.
        let invalid: &[u8] = &[0xff, 0xfe];
        assert_eq!(collator.compare_utf8(invalid, invalid), Ordering::Equal);
        // Antisymmetry across valid/invalid pairs.
        let forward = collator.compare_utf8(invalid, b"file1.txt");
        assert_eq!(
            forward,
            collator.compare_utf8(b"file1.txt", invalid).reverse()
        );
        // Two distinct invalid sequences tie in lossy form (both U+FFFD) and
        // are broken by raw byte order.
        let a: &[u8] = &[0xff];
        let b: &[u8] = &[0xfe];
        assert_eq!(collator.compare_utf8(a, b), Ordering::Greater);
        // A valid U+FFFD and an invalid sequence tie in lossy form; the raw
        // bytes (EF BF BD vs FF FE) break the tie.
        let replacement = "\u{FFFD}".as_bytes();
        assert_eq!(collator.compare_utf8(replacement, invalid), Ordering::Less);
        assert_eq!(
            collator.compare_utf8(invalid, replacement),
            Ordering::Greater
        );
    }

    #[test]
    fn natural_collator_is_a_total_order() {
        let collator = NaturalCollator::from_locale(Locale::UNKNOWN);
        let items: Vec<&str> = vec![
            "",
            "a",
            "A",
            "z",
            "Z",
            "\u{e9}",    // é (precomposed)
            "e\u{0301}", // e + combining acute (collation-equal to é)
            "\u{4e2d}",  // 中
            "\u{1f600}", // 😀
            "!",
            "-",
            "18446744073709551616", // > u64::MAX
            "99999999999999999999999999999",
            "-5",
            "5",
            "file01.txt",
            "file1.txt",
            "Tigers (2)",
            "Tigers (10)",
        ];

        // Reflexive Equal, antisymmetric, and Equal iff byte-identical.
        for a in &items {
            assert_eq!(collator.compare(a, a), Ordering::Equal);
            for b in &items {
                let ab = collator.compare(a, b);
                assert_eq!(ab, collator.compare(b, a).reverse());
                assert_eq!(ab == Ordering::Equal, a == b);
            }
        }

        // Transitive over all triples.
        for a in &items {
            for b in &items {
                for c in &items {
                    let ab = collator.compare(a, b);
                    let bc = collator.compare(b, c);
                    let ac = collator.compare(a, c);
                    if ab == Ordering::Less && bc == Ordering::Less {
                        assert_eq!(ac, Ordering::Less, "{a:?} < {b:?} < {c:?}");
                    }
                    if ab == Ordering::Greater && bc == Ordering::Greater {
                        assert_eq!(ac, Ordering::Greater, "{a:?} > {b:?} > {c:?}");
                    }
                }
            }
        }

        // Sorting from forward and reverse starting orders agrees exactly.
        let mut forward: Vec<&str> = items.clone();
        forward.sort_by(|a, b| collator.compare(a, b));
        let mut backward: Vec<&str> = items.iter().rev().copied().collect();
        backward.sort_by(|a, b| collator.compare(a, b));
        assert_eq!(forward, backward);
    }

    #[test]
    fn natural_collator_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<NaturalCollator>();
    }
}

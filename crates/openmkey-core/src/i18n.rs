//! Interface language (French / English) shared by the core and the UI.
//!
//! Strings are written in French in the source with their English counterpart next to them
//! (`tr!("Bonjour", "Hello")`), so a missing translation can never happen.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().get(..2)? {
            "fr" => Some(Lang::Fr),
            "en" => Some(Lang::En),
            _ => None,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    LANG.store(matches!(lang, Lang::En) as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    if is_en() {
        Lang::En
    } else {
        Lang::Fr
    }
}

#[inline]
pub fn is_en() -> bool {
    LANG.load(Ordering::Relaxed) == 1
}

/// System language from the usual locale variables: French for `fr*`, English otherwise.
pub fn detect() -> Lang {
    detect_from(|k| std::env::var(k).ok())
}

pub fn detect_from(get: impl Fn(&str) -> Option<String>) -> Lang {
    // LANGUAGE is a priority list ("fr:en"); LC_ALL > LC_MESSAGES > LANG otherwise.
    for key in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(v) = get(key).filter(|v| !v.is_empty()) {
            let first = v.split(':').next().unwrap_or("");
            if first == "C" || first == "POSIX" || first.starts_with("C.") {
                continue;
            }
            return if first.to_ascii_lowercase().starts_with("fr") {
                Lang::Fr
            } else {
                Lang::En
            };
        }
    }
    Lang::En
}

/// `tr!("français", "English")` → `&'static str`;
/// `tr!("{} DPI", "{} DPI", x)` → `String` (format arguments after both strings).
#[macro_export]
macro_rules! tr {
    ($fr:literal, $en:literal $(,)?) => {
        if $crate::i18n::is_en() {
            $en
        } else {
            $fr
        }
    };
    ($fr:literal, $en:literal, $($arg:tt)+) => {
        if $crate::i18n::is_en() {
            format!($en, $($arg)+)
        } else {
            format!($fr, $($arg)+)
        }
    };
}

/// Like [`tr!`] but always formats (inline `{name}` captures).
#[macro_export]
macro_rules! trf {
    ($fr:literal, $en:literal $(,)?) => {
        if $crate::i18n::is_en() {
            format!($en)
        } else {
            format!($fr)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_language() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(a, _)| *a == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(detect_from(env(&[("LANG", "fr_FR.UTF-8")])), Lang::Fr);
        assert_eq!(detect_from(env(&[("LANG", "en_US.UTF-8")])), Lang::En);
        assert_eq!(
            detect_from(env(&[("LANGUAGE", "fr:en"), ("LANG", "en_US.UTF-8")])),
            Lang::Fr
        );
        assert_eq!(
            detect_from(env(&[("LC_ALL", "C"), ("LANG", "fr_CA.UTF-8")])),
            Lang::Fr
        );
        assert_eq!(detect_from(env(&[("LANG", "de_DE.UTF-8")])), Lang::En);
        assert_eq!(detect_from(env(&[])), Lang::En);
    }
}

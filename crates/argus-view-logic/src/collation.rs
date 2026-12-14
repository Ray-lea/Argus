//! Locale-aware collation ordering with an injected platform provider.
//! When no provider is configured (e.g. non-Windows targets or unit tests),
//! collation falls back to case-insensitive UTF-8 ordering.
use argus_core::i18n::Locale;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

/// A string's collation key: keys order as their strings collate.
#[derive(Clone, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SortKey(Arc<[u8]>);

impl SortKey {
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self(bytes.into())
    }
}

/// Platform provider computing locale-aware collation keys.
pub trait CollationProvider: Send + Sync + 'static {
    /// Returns the sort key bytes for `text` in `locale`, or `None` to fall back
    /// to code-point ordering.
    fn sort_key(&self, locale: &Locale, text: &str) -> Option<Arc<[u8]>>;
}

fn fallback_bytes(text: &str) -> Arc<[u8]> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 {
            let (num, tail) = rest.split_at(digits);
            let sig = num.trim_start_matches('0');
            out.push(b'0');
            let len = (sig.len().min(u16::MAX as usize)) as u16;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(&sig.as_bytes()[..len as usize]);
            rest = tail;
            continue;
        }
        let non_digits = rest
            .char_indices()
            .find(|(_, c)| c.is_ascii_digit())
            .map_or(rest.len(), |(idx, _)| idx);
        let (chunk, tail) = rest.split_at(non_digits);
        out.extend_from_slice(chunk.to_lowercase().as_bytes());
        rest = tail;
    }
    out.into()
}

struct FallbackCollationProvider;

impl CollationProvider for FallbackCollationProvider {
    fn sort_key(&self, _locale: &Locale, text: &str) -> Option<Arc<[u8]>> {
        Some(fallback_bytes(text))
    }
}

static PROVIDER: OnceLock<Box<dyn CollationProvider>> = OnceLock::new();

/// Registers the platform collation provider once at startup.
pub fn set_provider(provider: impl CollationProvider) {
    let _ = PROVIDER.set(Box::new(provider));
}

fn active_provider() -> &'static dyn CollationProvider {
    PROVIDER
        .get()
        .map(|b| b.as_ref())
        .unwrap_or(&FallbackCollationProvider)
}

/// Keys of recent names by locale, kept in a two-generation cache so bursts of
/// 50k+ connection names do not wipe hot process/column keys all at once.
struct Keys {
    locale: Option<Locale>,
    current: HashMap<Box<str>, SortKey>,
    previous: HashMap<Box<str>, SortKey>,
}

static KEYS: LazyLock<RwLock<Keys>> = LazyLock::new(|| {
    RwLock::new(Keys {
        locale: None,
        current: HashMap::new(),
        previous: HashMap::new(),
    })
});

/// Cached keys per generation before rotating to `previous`.
const CACHED: usize = 16_384;

impl Keys {
    fn get_cached(&self, locale: &Locale, text: &str) -> Option<SortKey> {
        // Only read-lock hit `current`; keys resting in `previous` fall
        // through once to `key()` to promote into `current` without
        // recomputing via the collation provider, so hot keys survive rotation.
        (self.locale == Some(*locale))
            .then(|| self.current.get(text).cloned())
            .flatten()
    }

    fn key(&mut self, provider: &dyn CollationProvider, locale: &Locale, text: &str) -> SortKey {
        if self.locale != Some(*locale) {
            self.locale = Some(*locale);
            self.current.clear();
            self.previous.clear();
            if self.current.capacity() > CACHED / 4 {
                self.current.shrink_to(CACHED / 4);
            }
            if self.previous.capacity() > CACHED / 4 {
                self.previous.shrink_to(CACHED / 4);
            }
        }
        if let Some(key) = self.current.get(text) {
            return key.clone();
        }
        if let Some((owned, key)) = self.previous.remove_entry(text) {
            if self.current.len() >= CACHED {
                self.previous = std::mem::take(&mut self.current);
            }
            self.current.insert(owned, key.clone());
            return key;
        }
        if self.current.len() >= CACHED {
            self.previous = std::mem::take(&mut self.current);
        }
        let key = SortKey(
            provider
                .sort_key(locale, text)
                .unwrap_or_else(|| fallback_bytes(text)),
        );
        self.current.insert(text.into(), key.clone());
        key
    }
}

fn read_keys() -> std::sync::RwLockReadGuard<'static, Keys> {
    KEYS.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write_keys() -> std::sync::RwLockWriteGuard<'static, Keys> {
    KEYS.write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Computes a key in `locale` using an explicit [`CollationProvider`].
pub fn key_with(provider: &dyn CollationProvider, locale: &Locale, text: &str) -> SortKey {
    SortKey(
        provider
            .sort_key(locale, text)
            .unwrap_or_else(|| fallback_bytes(text)),
    )
}

/// Compares `a` against `b` in `locale` using an explicit [`CollationProvider`].
pub fn compare_with(
    provider: &dyn CollationProvider,
    locale: &Locale,
    a: &str,
    b: &str,
) -> Ordering {
    key_with(provider, locale, a).cmp(&key_with(provider, locale, b))
}

/// The key of `text` in `locale` using the active provider cache.
pub fn key_for(locale: &Locale, text: &str) -> SortKey {
    if let Some(cached) = read_keys().get_cached(locale, text) {
        return cached;
    }
    write_keys().key(active_provider(), locale, text)
}

/// The key of `text` in the interface language.
pub fn key(text: &str) -> SortKey {
    let locale = argus_core::i18n::locale();
    key_for(&locale, text)
}

/// `a` against `b` as the interface language orders names.
pub fn compare(a: &str, b: &str) -> Ordering {
    let locale = argus_core::i18n::locale();
    if let (Some(a_key), Some(b_key)) = {
        let cache = read_keys();
        (cache.get_cached(&locale, a), cache.get_cached(&locale, b))
    } {
        return a_key.cmp(&b_key);
    }
    let provider = active_provider();
    let mut cache = write_keys();
    let a = cache.key(provider, &locale, a);
    a.cmp(&cache.key(provider, &locale, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestNumericProvider;

    impl CollationProvider for TestNumericProvider {
        fn sort_key(&self, locale: &Locale, text: &str) -> Option<Arc<[u8]>> {
            let prefix = match locale {
                Locale::ZhCn => 1u8,
                _ => 2u8,
            };
            let mut out = vec![prefix];
            out.extend_from_slice(text.to_lowercase().as_bytes());
            Some(out.into())
        }
    }

    #[test]
    fn fallback_provider_orders_case_insensitively() {
        let fallback = FallbackCollationProvider;
        assert_eq!(
            key_with(&fallback, &Locale::EnUs, "Alpha"),
            key_with(&fallback, &Locale::EnUs, "alpha")
        );
        assert_eq!(
            compare_with(&fallback, &Locale::EnUs, "alpha", "BETA"),
            Ordering::Less
        );
    }

    #[test]
    fn explicit_provider_receives_locale_without_global_state() {
        let provider = TestNumericProvider;
        assert_ne!(
            key_with(&provider, &Locale::ZhCn, "a"),
            key_with(&provider, &Locale::EnUs, "a")
        );
    }

    #[test]
    fn promoted_keys_from_previous_generation_survive_second_rotation() {
        use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

        struct CountingProvider(AtomicUsize);
        impl CollationProvider for CountingProvider {
            fn sort_key(&self, _locale: &Locale, text: &str) -> Option<Arc<[u8]>> {
                self.0.fetch_add(1, AtomicOrdering::Relaxed);
                Some(fallback_bytes(text))
            }
        }

        let provider = CountingProvider(AtomicUsize::new(0));
        let mut cache = Keys {
            locale: Some(Locale::EnUs),
            current: HashMap::new(),
            previous: HashMap::new(),
        };

        // Insert a hot key and rotate it into `previous`.
        let hot = cache.key(&provider, &Locale::EnUs, "hot.exe");
        assert_eq!(provider.0.load(AtomicOrdering::Relaxed), 1);
        cache.previous = std::mem::take(&mut cache.current);

        // `get_cached` misses on `previous` so callers fall through to `key()`,
        // which promotes the entry into `current` without recomputing it.
        assert!(cache.get_cached(&Locale::EnUs, "hot.exe").is_none());
        assert_eq!(cache.key(&provider, &Locale::EnUs, "hot.exe"), hot);
        assert_eq!(provider.0.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(
            cache.get_cached(&Locale::EnUs, "hot.exe"),
            Some(hot.clone())
        );

        // After a second rotation, the promoted key still lives in `previous`
        // and promotes again without invoking the provider.
        cache.previous = std::mem::take(&mut cache.current);
        assert_eq!(cache.key(&provider, &Locale::EnUs, "hot.exe"), hot);
        assert_eq!(provider.0.load(AtomicOrdering::Relaxed), 1);
    }
}

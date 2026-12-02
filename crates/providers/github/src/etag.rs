use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedResponse {
    pub(crate) etag: String,
    pub(crate) body: String,
    pub(crate) link: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct EtagCache {
    entries: HashMap<String, CachedResponse>,
}

impl EtagCache {
    pub(crate) fn get(&self, url: &str) -> Option<&CachedResponse> {
        self.entries.get(url)
    }

    pub(crate) fn store(&mut self, url: &str, etag: String, body: String, link: Option<String>) {
        self.entries
            .insert(url.to_string(), CachedResponse { etag, body, link });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(etag: &str, body: &str, link: Option<&str>) -> CachedResponse {
        CachedResponse {
            etag: etag.to_string(),
            body: body.to_string(),
            link: link.map(str::to_string),
        }
    }

    #[test]
    fn stores_and_returns_entries_per_url() {
        let mut cache = EtagCache::default();
        cache.store(
            "https://api/a",
            "\"e1\"".to_string(),
            "body-a".to_string(),
            None,
        );
        assert_eq!(
            cache.get("https://api/a"),
            Some(&entry("\"e1\"", "body-a", None))
        );
        assert_eq!(cache.get("https://api/b"), None);
    }

    #[test]
    fn storing_again_overwrites() {
        let mut cache = EtagCache::default();
        cache.store("u", "\"1\"".to_string(), "old".to_string(), None);
        cache.store(
            "u",
            "\"2\"".to_string(),
            "new".to_string(),
            Some("<u2>; rel=\"next\"".to_string()),
        );
        assert_eq!(
            cache.get("u"),
            Some(&entry("\"2\"", "new", Some("<u2>; rel=\"next\"")))
        );
    }
}

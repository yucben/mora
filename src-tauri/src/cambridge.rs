const PREFIX: &str = "https://dictionary.cambridge.org/dictionary/english-chinese-simplified/";

pub fn is_entry(url: &str) -> bool {
    let Some(word) = url.strip_prefix(PREFIX) else {
        return false;
    };
    word.split('-')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase()))
}

#[test]
fn accepts_only_single_cambridge_entries() {
    for word in ["an", "well-known", "don-t"] {
        assert!(is_entry(&format!("{PREFIX}{word}")), "{}", word);
    }
    for suffix in [
        "", "-", "A", "a/b", "a%2Fb", "a?b", "a#b", "a&b", "a%20b", "don't", "don%27t",
    ] {
        assert!(!is_entry(&format!("{PREFIX}{suffix}")), "{}", suffix);
    }
    for other in [
        "http://dictionary.cambridge.org",
        "https://dictionary.cambridge.org.example.com",
        "https://dictionary.cambridge.org@example.com",
        "https://dictionary.cambridge.org:444",
        "file:///C:",
    ] {
        let url = format!("{other}/dictionary/english-chinese-simplified/an");
        assert!(!is_entry(&url), "{}", other);
    }
}

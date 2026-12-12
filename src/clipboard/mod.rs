//! Clipboard access and strict URL validation.
//!
//! The clipboard is read only when the caller explicitly asks (shortcut press or Retry).
//! Nothing here polls, monitors, clears, or writes the clipboard.

/// Hard cap on clipboard text we are willing to process at all.
pub const MAX_CLIPBOARD_BYTES: usize = 16 * 1024;

/// Why clipboard content could not be turned into a URL. Carries no user data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardError {
    /// The OS clipboard could not be opened or read.
    Unavailable,
    /// The clipboard holds no text (empty, image, files…).
    NoText,
    /// Text was present but empty after trimming whitespace.
    Empty,
    /// Content exceeds [`MAX_CLIPBOARD_BYTES`].
    TooLarge,
    /// No http(s) link anywhere in the text.
    NoUrl,
    /// Two or more different http(s) links; we don't guess which one was meant.
    SeveralUrls,
    /// Scheme other than http/https, or a relative URL.
    UnsupportedScheme,
    /// Looks like an http(s) URL but is malformed or has an invalid host.
    Malformed,
}

impl ClipboardError {
    /// Stable code for diagnostics logs.
    pub fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "clipboard_unavailable",
            Self::NoText => "clipboard_no_text",
            Self::Empty => "clipboard_empty",
            Self::TooLarge => "clipboard_too_large",
            Self::NoUrl => "url_none",
            Self::SeveralUrls => "url_several",
            Self::UnsupportedScheme => "url_unsupported_scheme",
            Self::Malformed => "url_malformed",
        }
    }

    /// User-facing message. Never includes clipboard content.
    pub fn message(self) -> &'static str {
        match self {
            Self::Unavailable => "Couldn't read the clipboard. Another app may be using it.",
            Self::NoText => "The clipboard doesn't contain text. Copy a link and try again.",
            Self::Empty => "The clipboard is empty. Copy a link and try again.",
            Self::TooLarge => "The clipboard content is far too long to be a link.",
            Self::NoUrl => "The clipboard doesn't contain a web link. Copy a link starting with http:// or https://.",
            Self::SeveralUrls => "The clipboard contains more than one link. Copy just the one you want.",
            Self::UnsupportedScheme => "Only web links starting with http:// or https:// are supported.",
            Self::Malformed => "The copied link isn't a valid web address.",
        }
    }
}

/// Find the one http(s) link in clipboard text and return it exactly as copied, without
/// rewriting it. The text may be just the link or a sentence around it; punctuation that
/// isn't part of the link (a trailing full stop, quotes, an unmatched closing bracket) is
/// left out. Several different links are an error rather than a guess.
pub fn validate_url(raw: &str) -> Result<String, ClipboardError> {
    if raw.len() > MAX_CLIPBOARD_BYTES {
        return Err(ClipboardError::TooLarge);
    }
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return Err(ClipboardError::Empty);
    }
    // The whole text is one link: take it as is (keeps e.g. a trailing "." that is part of it).
    let whole = if cleaned.chars().any(ends_link) { Err(ClipboardError::NoUrl) } else { validate_single(cleaned) };
    if whole.is_ok() {
        return whole;
    }

    let mut found: Vec<&str> = Vec::new();
    let mut first_err = None;
    for candidate in link_candidates(cleaned) {
        match validate_single(candidate) {
            Ok(_) if !found.contains(&candidate) => found.push(candidate),
            Ok(_) => {}
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    match found.as_slice() {
        [one] => Ok((*one).to_owned()),
        [] => Err(first_err.unwrap_or(whole.unwrap_err())),
        _ => Err(ClipboardError::SeveralUrls),
    }
}

/// Whitespace, control characters, and the invisible characters some pages add to copied text.
fn ends_link(c: char) -> bool {
    c.is_whitespace() || c.is_control() || matches!(c, '\u{200b}' | '\u{2060}' | '\u{feff}')
}

/// Every `http://` / `https://` run in `text`, cut at whitespace or a delimiter and with
/// trailing punctuation removed. A link nested inside another (`?next=https://…`) is part
/// of the outer one, not a candidate of its own.
fn link_candidates(text: &str) -> Vec<&str> {
    // ASCII lowercasing keeps byte offsets, so indices into `lower` are valid in `text`.
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find("http").map(|i| i + from) {
        if !(lower[i..].starts_with("http://") || lower[i..].starts_with("https://")) {
            from = i + 4;
            continue;
        }
        let len = text[i..].find(|c| ends_link(c) || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(text.len() - i);
        let len = text[i..i + len].find("](").unwrap_or(len); // Markdown: [https://…](https://…)
        out.push(trim_trailing(&text[i..i + len]));
        from = i + len;
    }
    out
}

/// Drop sentence punctuation and closing brackets that have no opening one in the link.
// shortcut: ASCII punctuation only; add CJK marks (。、) if users copy links from such text.
fn trim_trailing(mut s: &str) -> &str {
    loop {
        let Some(last) = s.chars().last() else { return s };
        let strip = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '…' => true,
            ')' | ']' | '}' => {
                let open = match last {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                s.matches(open).count() < s.matches(last).count()
            }
            _ => false,
        };
        if !strip {
            return s;
        }
        s = &s[..s.len() - last.len_utf8()];
    }
}

/// Strict check of one whitespace-free string that should be exactly one http(s) URL.
fn validate_single(cleaned: &str) -> Result<String, ClipboardError> {
    let lower = cleaned.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        // Distinguish "some other scheme" from "not a URL at all".
        return Err(match url::Url::parse(cleaned) {
            Ok(_) => ClipboardError::UnsupportedScheme,
            Err(url::ParseError::RelativeUrlWithoutBase) if cleaned.starts_with('/') => ClipboardError::UnsupportedScheme,
            Err(_) if cleaned.contains("://") => ClipboardError::UnsupportedScheme,
            Err(_) => ClipboardError::NoUrl,
        });
    };
    // The url crate is lenient with "http:///x" and backslashes; we are not.
    if rest.is_empty() || rest.starts_with('/') || cleaned.contains('\\') {
        return Err(ClipboardError::Malformed);
    }

    let parsed = url::Url::parse(cleaned).map_err(|_| ClipboardError::Malformed)?;
    match parsed.host() {
        Some(url::Host::Domain(d)) if valid_domain(d) => {}
        Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) => {}
        _ => return Err(ClipboardError::Malformed),
    }
    Ok(cleaned.to_owned())
}

fn valid_domain(d: &str) -> bool {
    let d = d.strip_suffix('.').unwrap_or(d);
    !d.is_empty()
        && d.len() <= 253
        && d.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

/// Read clipboard text exactly once. Blocking; call from a worker thread.
pub fn read_text_once() -> Result<String, ClipboardError> {
    let mut cb = arboard::Clipboard::new().map_err(|_| ClipboardError::Unavailable)?;
    match cb.get_text() {
        Ok(t) => Ok(t),
        Err(arboard::Error::ContentNotAvailable) => Err(ClipboardError::NoText),
        Err(_) => Err(ClipboardError::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ClipboardError::*;

    #[test]
    fn accepts_and_preserves_path_query_fragment() {
        let u = "https://example.com/a/b?x=1&token=abc#frag";
        assert_eq!(validate_url(u).unwrap(), u);
        let u = "HTTP://Example.COM:8080/Path?Q=%20#F";
        assert_eq!(validate_url(u).unwrap(), u, "must not rewrite case or encoding");
        assert!(validate_url("http://localhost:3000").is_ok());
        assert!(validate_url("http://192.168.1.10/x").is_ok());
        assert!(validate_url("https://[::1]:8443/").is_ok());
        assert!(validate_url("https://bücher.example/").is_ok());
    }

    #[test]
    fn trims_whitespace_and_line_endings() {
        assert_eq!(validate_url("  https://a.example/x \r\n").unwrap(), "https://a.example/x");
        assert_eq!(validate_url("\n\t https://a.example \r").unwrap(), "https://a.example");
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(validate_url(""), Err(Empty));
        assert_eq!(validate_url(" \r\n\t "), Err(Empty));
    }

    #[test]
    fn rejects_unsupported_schemes_and_relative() {
        for s in ["ftp://example.com", "file:///etc/passwd", "javascript:alert(1)", "mailto:a@b.c", "/relative/path", "data:text/plain,hi"]
        {
            assert_eq!(validate_url(s), Err(UnsupportedScheme), "{s}");
        }
    }

    #[test]
    fn rejects_malformed_hosts() {
        for s in [
            "https://",
            "http:///example.com",
            "https://-bad-.com",
            "https://a..b",
            "http:\\\\example.com",
            "https://:80",
            "https://ex$ample.com",
            "https://example.com:99999",
        ] {
            assert!(validate_url(s).is_err(), "{s}");
        }
        assert_eq!(validate_url("https://a..b"), Err(Malformed));
    }

    #[test]
    fn extracts_the_link_from_surrounding_text() {
        let u = "https://github.com/DanonekTM/QR-Bridge/releases/latest";
        for s in [
            "this is the link https://github.com/DanonekTM/QR-Bridge/releases/latest please check it out",
            "see https://github.com/DanonekTM/QR-Bridge/releases/latest.",
            "Link: https://github.com/DanonekTM/QR-Bridge/releases/latest, thanks!",
            "(https://github.com/DanonekTM/QR-Bridge/releases/latest)",
            "[release](https://github.com/DanonekTM/QR-Bridge/releases/latest)",
            "[https://github.com/DanonekTM/QR-Bridge/releases/latest](https://github.com/DanonekTM/QR-Bridge/releases/latest)",
            "https://github.com/DanonekTM/QR-Bridge/releases/latest\u{200b}",
            "\u{feff}https://github.com/DanonekTM/QR-Bridge/releases/latest\u{2060}",
            "<https://github.com/DanonekTM/QR-Bridge/releases/latest>",
            "\"https://github.com/DanonekTM/QR-Bridge/releases/latest\"",
            "'https://github.com/DanonekTM/QR-Bridge/releases/latest'",
            "line one\r\nhttps://github.com/DanonekTM/QR-Bridge/releases/latest\r\nline three",
            "same link twice https://github.com/DanonekTM/QR-Bridge/releases/latest and https://github.com/DanonekTM/QR-Bridge/releases/latest",
            "the http protocol: https://github.com/DanonekTM/QR-Bridge/releases/latest",
        ] {
            assert_eq!(validate_url(s).as_deref(), Ok(u), "{s}");
        }
        // Brackets that belong to the link are kept; a nested link is part of the outer one.
        assert_eq!(
            validate_url("read https://en.wikipedia.org/wiki/Rust_(language) now").unwrap(),
            "https://en.wikipedia.org/wiki/Rust_(language)"
        );
        assert_eq!(
            validate_url("(https://en.wikipedia.org/wiki/Rust_(language))").unwrap(),
            "https://en.wikipedia.org/wiki/Rust_(language)"
        );
        assert_eq!(
            validate_url("go to https://a.example/?next=https://b.example/x ok").unwrap(),
            "https://a.example/?next=https://b.example/x"
        );
        // A space ends a link, so a host split by one keeps only its first part.
        assert_eq!(validate_url("https://exa mple.com").unwrap(), "https://exa");
        // Case and encoding inside the link are untouched.
        assert_eq!(validate_url("Open HTTPS://Example.COM/A%20B?Q=1#F please").unwrap(), "HTTPS://Example.COM/A%20B?Q=1#F");
    }

    #[test]
    fn odd_text_never_panics() {
        for s in [
            "http",
            "https://",
            "httpé",
            "ħttp://x.example",
            "é https://bücher.example/ü。",
            "https://x.example/))))",
            "((((",
            "http://http://",
            "…https://a.example…",
        ] {
            let _ = validate_url(s);
        }
        assert_eq!(validate_url("…https://a.example/ü…").unwrap(), "https://a.example/ü");
    }

    #[test]
    fn several_different_links_or_none() {
        assert_eq!(validate_url("https://a.example https://b.example"), Err(SeveralUrls));
        assert_eq!(validate_url("first https://a.example\nthen https://b.example."), Err(SeveralUrls));
        assert_eq!(validate_url("example.com"), Err(NoUrl));
        assert_eq!(validate_url("just some words"), Err(NoUrl));
        assert_eq!(validate_url("see ftp://example.com"), Err(NoUrl));
        // An invalid link with nothing else to choose reports why it is invalid.
        assert_eq!(validate_url("see https://a..b here"), Err(Malformed));
        // A broken link next to a good one doesn't block the good one.
        assert_eq!(validate_url("https://a..b or https://ok.example").unwrap(), "https://ok.example");
    }

    #[test]
    fn rejects_oversized_content() {
        let big = format!("https://a.example/{}", "a".repeat(MAX_CLIPBOARD_BYTES));
        assert_eq!(validate_url(&big), Err(TooLarge));
    }

    #[test]
    fn messages_are_distinct() {
        let all = [Unavailable, NoText, Empty, TooLarge, NoUrl, SeveralUrls, UnsupportedScheme, Malformed];
        let msgs: std::collections::HashSet<_> = all.iter().map(|e| e.message()).collect();
        assert_eq!(msgs.len(), all.len());
    }
}

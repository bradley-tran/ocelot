//! Turns what a person types into an address.

use std::path::Path;

use url::Url;

/// Accepts a full URL, a local file, or an address without `https://`.
pub fn parse(text: &str) -> Result<Url, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("No address given".into());
    }
    if Path::new(text).is_file()
        && let Ok(path) = std::fs::canonicalize(text)
    {
        return Url::from_file_path(path).map_err(|()| format!("Not a usable path: {text}"));
    }
    let full = if text.contains("://") {
        text.to_owned()
    } else {
        // Local servers rarely have a certificate.
        let is_local = ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
            text.strip_prefix(host)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
        });
        format!("{}://{text}", if is_local { "http" } else { "https" })
    };
    let url =
        Url::parse(&full).map_err(|error| format!("Not a valid address: {text} ({error})"))?;
    match url.scheme() {
        "http" | "https" | "file" => Ok(url),
        scheme => Err(format!("Cannot open {scheme}: addresses")),
    }
}

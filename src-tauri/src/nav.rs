//! Navigation policy + page-to-shell signalling for tab pages.
//!
//! Tab pages get zero Tauri IPC. The init script reports the page
//! state (URL + title), download filenames, and browser shortcuts
//! (Cmd+T/W/L/R) by navigating a hidden iframe to a same-origin
//! signal path; Rust intercepts it in `on_navigation` and never
//! loads it. Signalling through a hidden iframe (never
//! `location.assign`) cannot disturb the page's own load — the
//! pattern proven in Z Deck.
//!
//! Plain http/https navigations always stay in-app (login redirects
//! through unlisted provider hosts included — handing those to the
//! system browser was the Z Deck "kelempar ke browser" bug).
//! `mailto:`/`tel:` go to the system handler; every other scheme is
//! refused so a hostile page cannot launch arbitrary apps.

use tauri::Url;

/// Page state signal: payload is percent-encoded JSON
/// `{"url": "...", "title": "..."}`.
pub const STATE_PREFIX: &str = "/__z-browser-state/";
/// Download filename signal, sent just before a download-attribute
/// click proceeds so blob: downloads keep their real filename.
pub const DOWNLOAD_NAME_PREFIX: &str = "/__z-browser-download-name/";
/// Shortcut signal: payload is `new-tab` | `close-tab` | `address`
/// | `reload`.
pub const KEY_PREFIX: &str = "/__z-browser-key/";

/// May this URL load inside a tab page?
pub fn navigation_allowed(url: &Url) -> bool {
    matches!(
        url.scheme(),
        "http" | "https" | "about" | "data" | "blob"
    )
}

/// Schemes handed to the system handler (mail app, phone app).
pub fn is_system_scheme(url: &Url) -> bool {
    matches!(url.scheme(), "mailto" | "tel")
}

/// Auth-ish hosts whose popups must stay real popup windows (the
/// opener page may be waiting on `postMessage`); every other
/// new-window request becomes a new sidebar tab instead.
pub fn is_auth_host(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    [
        "accounts.google.com",
        "appleid.apple.com",
        "idmsa.apple.com",
        "login.microsoftonline.com",
        "login.live.com",
        "www.facebook.com",
        "facebook.com",
    ]
    .iter()
    .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

/// Percent-encoded payload of a signal path with the given prefix.
pub fn signal_payload(url: &Url, prefix: &str) -> Option<String> {
    let encoded = url.path().strip_prefix(prefix)?;
    if encoded.len() > 8192 {
        return None;
    }
    percent_decode(encoded)
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = input.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Normalize what the owner typed in the address field into a URL:
/// a full URL stays, a bare host gets https:// (http:// for
/// localhost), anything else becomes a Google search.
pub fn normalize_address(input: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(url) = Url::parse(text) {
        if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() {
            return Some(url.to_string());
        }
    }
    let looks_like_host = !text.contains(char::is_whitespace)
        && (text.contains('.')
            || text.starts_with("localhost")
            || text.starts_with("127.0.0.1"));
    if looks_like_host {
        let scheme = if text.starts_with("localhost") || text.starts_with("127.0.0.1") {
            "http"
        } else {
            "https"
        };
        if let Ok(url) = Url::parse(&format!("{scheme}://{text}")) {
            if url.host_str().is_some() {
                return Some(url.to_string());
            }
        }
    }
    let mut search = Url::parse("https://www.google.com/search").ok()?;
    search.query_pairs_mut().append_pair("q", text);
    Some(search.to_string())
}

/// Init script for tab pages (and auth popups). Reports URL/title
/// changes, download filenames, and Cmd shortcuts through hidden
/// iframes; the page itself never gets IPC.
pub fn init_script() -> &'static str {
    r#"(function () {
  if (window.__zBrowser) return;
  window.__zBrowser = true;
  function signal(path) {
    try {
      var frame = document.createElement('iframe');
      frame.style.display = 'none';
      frame.src = path;
      (document.documentElement || document.body).appendChild(frame);
      setTimeout(function () { frame.remove(); }, 1000);
    } catch (e) {}
  }
  var last = '';
  function report() {
    try {
      var payload = JSON.stringify({ url: location.href, title: document.title || '' });
      if (payload === last) return;
      last = payload;
      signal('/__z-browser-state/' + encodeURIComponent(payload));
    } catch (e) {}
  }
  window.addEventListener('load', report);
  window.addEventListener('popstate', report);
  window.addEventListener('hashchange', report);
  setInterval(report, 1000);
  report();
  document.addEventListener('click', function (event) {
    var node = event.target;
    while (node && node.tagName !== 'A') node = node.parentElement;
    if (!node || !node.hasAttribute || !node.hasAttribute('download')) return;
    // Signal the intended filename, then let the ORIGINAL click
    // proceed untouched. Never preventDefault + re-click later:
    // pages revoke blob URLs right after their click, so a delayed
    // synthetic click points at a dead blob (Z Deck download bug).
    var name = node.getAttribute('download') || '';
    if (!name) {
      try {
        var parts = new URL(node.href, location.href).pathname.split('/');
        name = decodeURIComponent(parts[parts.length - 1] || '');
      } catch (e) { name = ''; }
    }
    signal('/__z-browser-download-name/' + encodeURIComponent(name || 'unduhan'));
  }, true);
  document.addEventListener('keydown', function (event) {
    if (!event.metaKey || event.altKey || event.ctrlKey) return;
    var key = (event.key || '').toLowerCase();
    var action = null;
    if (key === 't') action = 'new-tab';
    else if (key === 'w') action = 'close-tab';
    else if (key === 'l') action = 'address';
    else if (key === 'r') action = 'reload';
    if (!action) return;
    event.preventDefault();
    signal('/__z-browser-key/' + action);
  }, true);
})();"#
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).unwrap()
    }

    #[test]
    fn address_normalization() {
        assert_eq!(
            normalize_address("youtube.com").as_deref(),
            Some("https://youtube.com/")
        );
        assert_eq!(
            normalize_address("https://muse.ai/chat").as_deref(),
            Some("https://muse.ai/chat")
        );
        assert_eq!(
            normalize_address("localhost:3000").as_deref(),
            Some("http://localhost:3000/")
        );
        let search = normalize_address("cara bikin thumbnail").unwrap();
        assert!(search.starts_with("https://www.google.com/search?q="), "{search}");
        assert_eq!(normalize_address("   "), None);
    }

    #[test]
    fn navigation_policy() {
        assert!(navigation_allowed(&url("https://example.com/")));
        assert!(navigation_allowed(&url("about:blank")));
        assert!(!navigation_allowed(&url("file:///etc/passwd")));
        assert!(!navigation_allowed(&url("javascript:alert(1)")));
        assert!(is_system_scheme(&url("mailto:a@b.c")));
        assert!(!is_system_scheme(&url("https://example.com/")));
    }

    #[test]
    fn auth_hosts_get_popups() {
        assert!(is_auth_host(&url("https://accounts.google.com/signin")));
        assert!(is_auth_host(&url("https://appleid.apple.com/auth")));
        assert!(!is_auth_host(&url("https://www.youtube.com/watch")));
        assert!(!is_auth_host(&url("https://accounts.google.com.evil.com/")));
    }

    #[test]
    fn signal_payload_decodes() {
        let u = url("https://example.com/__z-browser-key/new-tab");
        assert_eq!(signal_payload(&u, KEY_PREFIX).as_deref(), Some("new-tab"));
        assert_eq!(signal_payload(&u, STATE_PREFIX), None);
    }
}

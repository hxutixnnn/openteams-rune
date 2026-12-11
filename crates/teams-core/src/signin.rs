//! Embedded Teams web sign-in on macOS. The slot is a Rune `NativeView`;
//! this module attaches a `WKWebView` inside it, loads the Teams web page,
//! and polls a script that returns the same JSON shape the original Swift
//! app scrapes from MSAL storage. Off macOS the slot stays empty.

use rune::NativeView;

use crate::domain::Session;

pub const TEAMS_URL: &str = "https://teams.cloud.microsoft/";

/// A stock Safari user agent. A bare WKWebView announces itself as an
/// embedded web view, and the Teams web page rejects that with its
/// "browser version isn't supported" screen before any sign-in happens.
pub const SAFARI_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Safari/605.1.15";

/// Session script: the original app's MSAL extraction, plus oid and tid so
/// the Rust side can name the account and tenant without storing claims.
const SESSION_SCRIPT: &str = r#"(() => {
  if (location.origin !== 'https://teams.cloud.microsoft') return '';
  const decode = token => {
    const part = token.split('.')[1].replace(/-/g, '+').replace(/_/g, '/');
    return JSON.parse(decodeURIComponent(Array.from(atob(part), c => '%' + c.charCodeAt(0).toString(16).padStart(2, '0')).join('')));
  };
  for (const key of Object.keys(localStorage)) {
    if (!key.startsWith('msal.2|') || !key.includes('|accesstoken|') || !key.includes('https://chatsvcagg.teams.microsoft.com/')) continue;
    try {
      const token = JSON.parse(localStorage.getItem(key));
      if (token.clientId !== '5e3ce6c0-2b1f-4285-8d4b-75ee78787346' || Number(token.expiresOn) * 1000 <= Date.now() + 30000) continue;
      const claims = decode(token.secret);
      const routes = Object.keys(localStorage).filter(k => k.endsWith('.Discover.DISCOVER-REGION-GTM'));
      const matchingRoutes = routes.filter(k => k.includes(claims.oid));
      const matching = matchingRoutes.length === 1 ? matchingRoutes[0] : null;
      if (!matching) continue;
      const route = JSON.parse(localStorage.getItem(matching)).item;
      let messaging;
      for (const messagingKey of Object.keys(localStorage)) {
        if (!messagingKey.startsWith('msal.2|') || !messagingKey.includes('|accesstoken|') || !/https:\/\/ic3(?:-non-cae)?\.teams\.office\.com/.test(messagingKey)) continue;
        try {
          const candidate = JSON.parse(localStorage.getItem(messagingKey));
          const identity = decode(candidate.secret);
          if (candidate.clientId !== token.clientId || candidate.homeAccountId !== token.homeAccountId || identity.oid !== claims.oid || identity.tid !== claims.tid || Number(candidate.expiresOn) * 1000 <= Date.now() + 30000) continue;
          if (!['https://ic3.teams.office.com', 'https://ic3-non-cae.teams.office.com'].includes(identity.aud.replace(/\/$/, ''))) continue;
          messaging = {baseURL: route.chatServiceAfd, accessToken: candidate.secret, expiresAt: Number(candidate.expiresOn)};
          break;
        } catch (_) {}
      }
      let searchDir = {};
      for (const extraKey of Object.keys(localStorage)) {
        if (!extraKey.startsWith('msal.2|') || !extraKey.includes('|accesstoken|')) continue;
        try {
          const candidate = JSON.parse(localStorage.getItem(extraKey));
          if (candidate.clientId !== token.clientId || candidate.homeAccountId !== token.homeAccountId || Number(candidate.expiresOn) * 1000 <= Date.now() + 30000) continue;
          const identity = decode(candidate.secret);
          if (identity.oid !== claims.oid || identity.tid !== claims.tid) continue;
          const aud = identity.aud.replace(/\/$/, '');
          if (aud === 'https://outlook.office.com' && !searchDir.search) searchDir.search = {accessToken: candidate.secret, expiresAt: Number(candidate.expiresOn)};
          if (aud === 'https://api.spaces.skype.com' && !searchDir.directory) searchDir.directory = {accessToken: candidate.secret, expiresAt: Number(candidate.expiresOn)};
        } catch (_) {}
      }
      let refreshToken;
      for (const refreshKey of Object.keys(localStorage)) {
        if (!refreshKey.startsWith('msal.2|') || !refreshKey.includes('|refreshtoken|')) continue;
        try {
          const candidate = JSON.parse(localStorage.getItem(refreshKey));
          if (candidate.clientId === token.clientId && candidate.homeAccountId === token.homeAccountId && candidate.secret) {
            refreshToken = candidate.secret; break;
          }
        } catch (_) {}
      }
      return JSON.stringify({csaBaseURL: route.chatSvcAggAfd, accessToken: token.secret, expiresAt: Number(token.expiresOn), messaging, search: searchDir.search, directory: searchDir.directory, directoryBaseURL: route.middleTier, refreshToken, oid: claims.oid, tid: claims.tid, name: claims.name || ''});
    } catch (_) {}
  }
  return '';
})()"#;

pub fn session_from_json(text: &str) -> Option<Session> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let expiry = v.get("expiresAt").and_then(|x| x.as_f64()).map(|n| n.to_string());
    let (messaging_base, messaging_token) = match v.get("messaging") {
        Some(m) => (
            m.get("baseURL").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
            m.get("accessToken").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
        ),
        None => (String::new(), String::new()),
    };
    let extra = |k: &str| match v.get(k) {
        Some(m) => (
            m.get("accessToken").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
            m.get("expiresAt").and_then(|x| x.as_f64()).map(|n| n.to_string()),
        ),
        None => (String::new(), None),
    };
    let (search_token, search_expiry) = extra("search");
    let (directory_token, directory_expiry) = extra("directory");
    let session = Session {
        account_id: g("oid"),
        tenant_id: g("tid"),
        display_name: g("name"),
        csa_base: g("csaBaseURL"),
        csa_token: g("accessToken"),
        csa_expiry: expiry,
        messaging_base,
        messaging_token,
        search_token,
        search_expiry,
        directory_token,
        directory_expiry,
        directory_base: g("directoryBaseURL"),
        graph_token: String::new(),
        graph_expiry: None,
        refresh_token: g("refreshToken"),
        client_id: "5e3ce6c0-2b1f-4285-8d4b-75ee78787346".to_string(),
    };
    session.is_signed_in().then_some(session)
}

#[derive(Clone, Debug, PartialEq)]
pub enum SilentOutcome {
    Pending,
    Ready(Session),
    Failed,
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::time::Duration;
    use std::time::Instant;

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSView;
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSError, NSString, NSURL, NSURLRequest};
    use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
    use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::{SAFARI_UA, SESSION_SCRIPT, TEAMS_URL, SilentOutcome, session_from_json};
    use crate::domain::Session;
    use rune::NativeView;

    fn make_webview(mtm: MainThreadMarker, frame: CGRect) -> Retained<WKWebView> {
        // SAFETY: all calls run on the main thread with a live marker.
        unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(&WKWebsiteDataStore::defaultDataStore(mtm));
            let web = WKWebView::initWithFrame_configuration(mtm.alloc(), frame, &config);
            web.setCustomUserAgent(Some(&NSString::from_str(SAFARI_UA)));
            web
        }
    }

    fn load_teams(web: &WKWebView) {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(TEAMS_URL)) {
            let request = NSURLRequest::requestWithURL(&url);
            // SAFETY: request is a valid URL request for the Teams page.
            unsafe {
                web.loadRequest(&request);
            }
        }
    }

    fn eval_text(result: *mut AnyObject) -> Option<String> {
        if result.is_null() {
            return None;
        }
        // SAFETY: result is a live ObjC object in this callback.
        let obj: &AnyObject = unsafe { &*result };
        let class_name = obj.class().name().to_string_lossy();
        if !class_name.contains("String") && !class_name.contains("string") {
            return None;
        }
        // SAFETY: class check above proves an NSString here.
        let text_obj: &NSString = unsafe { &*(result.cast::<NSString>()) };
        Some(text_obj.to_string())
    }

    fn is_login_url(web: &WKWebView) -> bool {
        // SAFETY: web view is live on the main thread.
        let url = unsafe { web.URL() };
        let Some(url) = url else { return false };
        let text = url.absoluteString().map(|s| s.to_string()).unwrap_or_default();
        text.contains("login.microsoftonline.com") || text.contains("login.microsoft.com") || text.contains("login.live.com")
    }

    struct Host {
        web: Option<Retained<WKWebView>>,
        attached: bool,
        last_poll: Option<Instant>,
        pending: Option<String>,
        awaiting: bool,
    }

    impl Default for Host {
        fn default() -> Self {
            Self {
                web: None,
                attached: false,
                last_poll: None,
                pending: None,
                awaiting: false,
            }
        }
    }

    thread_local! {
        static HOST: RefCell<Host> = RefCell::new(Host::default());
    }

    fn container(slot: &NativeView) -> Option<Retained<NSView>> {
        let handle = slot.window_handle().ok()?;
        let ptr = match handle.as_raw() {
            RawWindowHandle::AppKit(ak) => ak.ns_view.as_ptr().cast::<NSView>(),
            _ => return None,
        };
        // SAFETY: the slot owns a live container on the main thread here.
        unsafe { Retained::retain(ptr) }
    }

    pub fn ensure_attached(slot: &NativeView) {
        HOST.with(|host| {
            let mut host = host.borrow_mut();
            if host.attached {
                if slot.in_window() {
                    if let Some(box_view) = container(slot) {
                        let bounds = box_view.bounds();
                        let frame = CGRect {
                            origin: CGPoint { x: 0.0, y: 0.0 },
                            size: CGSize { width: bounds.size.width, height: bounds.size.height },
                        };
                        if let Some(web) = &host.web {
                            web.setFrame(frame);
                        }
                    }
                }
                return;
            }
            if !slot.in_window() {
                return;
            }
            let Some(mtm) = MainThreadMarker::new() else { return };
            let Some(box_view) = container(slot) else { return };
            let bounds = box_view.bounds();
            let frame = CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize { width: bounds.size.width, height: bounds.size.height },
            };
            let web = make_webview(mtm, frame);
            box_view.addSubview(&web);
            load_teams(&web);
            host.web = Some(web);
            host.attached = true;
        });
    }

    pub fn poll_scrape(slot: &NativeView) -> Option<Session> {
        ensure_attached(slot);
        HOST.with(|host| {
            let mut host = host.borrow_mut();
            if let Some(text) = host.pending.take() {
                host.awaiting = false;
                return session_from_json(&text);
            }
            if host.awaiting {
                return None;
            }
            let due = host.last_poll.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(2));
            if !due {
                return None;
            }
            host.last_poll = Some(Instant::now());
            let Some(web) = host.web.clone() else { return None };
            host.awaiting = true;
            let script = NSString::from_str(SESSION_SCRIPT);
            let completion = block2::RcBlock::new(
                |result: *mut AnyObject, _error: *mut NSError| {
                    // JavaScript null arrives as NSNull, not a null pointer,
                    // and the script returns it whenever no session exists
                    // yet. Only a real NSString may be read as text; every
                    // other result class means "keep waiting".
                    let text = eval_text(result);
                    HOST.with(|h| {
                        let mut h = h.borrow_mut();
                        h.pending = text;
                        h.awaiting = false;
                    });
                },
            );
            // SAFETY: completion block only touches the thread-local host,
            // and WebKit retains it until the callback fires.
            unsafe {
                web.evaluateJavaScript_completionHandler(&script, Some(&completion));
            }
            None
        })
    }

    pub fn reload() {
        HOST.with(|host| {
            let mut host = host.borrow_mut();
            host.pending = None;
            host.awaiting = false;
            host.last_poll = None;
            let Some(web) = host.web.clone() else { return };
            load_teams(&web);
        });
    }

    struct SilentHost {
        web: Option<Retained<WKWebView>>,
        started: Option<Instant>,
        last_poll: Option<Instant>,
        pending: Option<String>,
        awaiting: bool,
    }

    impl Default for SilentHost {
        fn default() -> Self {
            Self {
                web: None,
                started: None,
                last_poll: None,
                pending: None,
                awaiting: false,
            }
        }
    }

    thread_local! {
        static SILENT: RefCell<SilentHost> = RefCell::new(SilentHost::default());
    }

    pub fn silent_start() {
        SILENT.with(|host| {
            let mut host = host.borrow_mut();
            if host.web.is_some() {
                return;
            }
            let Some(mtm) = MainThreadMarker::new() else { return };
            let frame = CGRect {
                origin: CGPoint { x: -1600.0, y: -1600.0 },
                size: CGSize { width: 800.0, height: 600.0 },
            };
            let web = make_webview(mtm, frame);
            load_teams(&web);
            host.web = Some(web);
            host.started = Some(Instant::now());
            host.last_poll = None;
            host.pending = None;
            host.awaiting = false;
        });
    }

    pub fn silent_stop() {
        SILENT.with(|host| {
            *host.borrow_mut() = SilentHost::default();
        });
    }

    pub fn silent_poll() -> SilentOutcome {
        SILENT.with(|host| {
            let mut host = host.borrow_mut();
            let Some(web) = host.web.clone() else {
                return SilentOutcome::Failed;
            };
            if let Some(text) = host.pending.take() {
                host.awaiting = false;
                if let Some(session) = session_from_json(&text) {
                    return SilentOutcome::Ready(session);
                }
            }
            if host.started.is_some_and(|t| t.elapsed() >= Duration::from_secs(15)) {
                return SilentOutcome::Failed;
            }
            if is_login_url(&web) {
                return SilentOutcome::Failed;
            }
            if host.awaiting {
                return SilentOutcome::Pending;
            }
            let due = host.last_poll.is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
            if !due {
                return SilentOutcome::Pending;
            }
            host.last_poll = Some(Instant::now());
            host.awaiting = true;
            let script = NSString::from_str(SESSION_SCRIPT);
            let completion = block2::RcBlock::new(
                |result: *mut AnyObject, _error: *mut NSError| {
                    let text = eval_text(result);
                    SILENT.with(|h| {
                        let mut h = h.borrow_mut();
                        h.pending = text;
                        h.awaiting = false;
                    });
                },
            );
            // SAFETY: completion block only touches the thread-local host,
            // and WebKit retains it until the callback fires.
            unsafe {
                web.evaluateJavaScript_completionHandler(&script, Some(&completion));
            }
            SilentOutcome::Pending
        })
    }
}

#[cfg(target_os = "macos")]
pub fn ensure_attached(slot: &NativeView) {
    mac::ensure_attached(slot);
}

#[cfg(not(target_os = "macos"))]
pub fn ensure_attached(_slot: &NativeView) {}

#[cfg(target_os = "macos")]
pub fn poll_scrape(slot: &NativeView) -> Option<Session> {
    mac::poll_scrape(slot)
}

#[cfg(not(target_os = "macos"))]
pub fn poll_scrape(_slot: &NativeView) -> Option<Session> {
    None
}

#[cfg(target_os = "macos")]
pub fn reload(_slot: &NativeView) {
    mac::reload();
}

#[cfg(not(target_os = "macos"))]
pub fn reload(_slot: &NativeView) {}

#[cfg(target_os = "macos")]
pub fn silent_start() {
    mac::silent_start();
}

#[cfg(not(target_os = "macos"))]
pub fn silent_start() {}

#[cfg(target_os = "macos")]
pub fn silent_stop() {
    mac::silent_stop();
}

#[cfg(not(target_os = "macos"))]
pub fn silent_stop() {}

#[cfg(target_os = "macos")]
pub fn silent_poll() -> SilentOutcome {
    mac::silent_poll()
}

#[cfg(not(target_os = "macos"))]
pub fn silent_poll() -> SilentOutcome {
    SilentOutcome::Failed
}

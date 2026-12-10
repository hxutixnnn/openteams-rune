//! OpenTeams in Rune plus rune-kit: live Teams chat reader.
//!
//! Version 1 scope: main window with a SplitView sidebar (collapse, resize,
//! peek-on-hover), conversation, and inspector pane; Settings panel;
//! embedded Teams web sign-in on macOS; live read polling with mark-read;
//! JSON cache. No live send. Headless `--scene`/`--snap` runs render layouts
//! from a prepared cache for verification.
//!
//! The shell skeleton follows opencode-rune's desktop shell
//! (`apps/desktop/src/shell/view`): a `window-column` on the deep ground, a
//! docked 240pt sidebar aside reaching into the 8pt gap before the one inset
//! panel surface, a 48pt sidebar header sharing the traffic lights, 28pt
//! action rows, and the left list as a vertical tabs strip with folder
//! section breaks. OpenTeams logic (state, polling, client, cache, sign-in)
//! sits on top; frame behaviour comes from rune-kit's `SplitView`.

mod cache;
mod client;
mod domain;
mod html;
mod keychain;
mod signin;

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use rune::tok::{self, type_};
use rune::{AppSpec, Chrome, Color, Cx, El, Key, KeyEvent, NativeView, ScrollSpec, Shadow, Spring, TextEdit, TextStyle, Tx, col, el, oklch, row, text};
use rune_kit::shell::{self, PaneMotion, PaneState, SidebarPeek, SidebarToggle, SplitView, TabBreak, TabItem, TabItemStatus, TabOrientation, TabStrip, Toolbar};
use rune_kit::{Button, ControlSize, CopyButton, IconButton, IconButtonVariant, Kit, Markdown, ScrollBar, ScrollBarStyle, Spinner, TextInput};

use client::TeamsRead;
use domain::{Chat, Folder, Message, Session};

/// Docked sidebar width (`SIDEBAR_W` in opencode-rune).
const SIDEBAR_W: f32 = 240.0;
/// Sidebar content insets (`--sidebar-inset-start` and `--sidebar-inset-end`).
const INSET_START: f32 = 11.0;
const INSET_END: f32 = 3.0;
#[cfg(target_os = "macos")]
const SIGNIN_NOTE: &str = "Sign in below with your Microsoft account. When finished, the session goes to your Mac Keychain and your chats load.";
#[cfg(not(target_os = "macos"))]
const SIGNIN_NOTE: &str = "The embedded Teams sign-in page is macOS only in version 1. This build has no other sign-in path yet.";
/// Sidebar action row text (`text-[13px] leading-[var(--line-height-compact)]`).
const ACTION_STYLE: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Main,
    Settings,
    SignIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InspectorTab {
    People,
    Search,
    Shared,
}

struct State {
    screen: Screen,
    tab: InspectorTab,
    chats: Vec<Chat>,
    folders: Vec<Folder>,
    messages: HashMap<String, Vec<Message>>,
    selected: Option<String>,
    search_edit: TextEdit,
    inspect_edit: TextEdit,
    unread_only: bool,
    signed_in: bool,
    account_label: String,
    session_expiry: String,
    status: String,
    session: Option<Session>,
    cache: cache::Cache,
    slot: NativeView,
    fetch_rx: Option<Receiver<FetchMsg>>,
    fetching: bool,
    needs_fetch: bool,
    next_fetch_at: Instant,
    sidebar: PaneState,
    inspector: PaneState,
    prefs_saved: cache::PanePrefs,
    pulses: HashMap<String, u32>,
    fetch_failed: bool,
    far_from_bottom: bool,
    hover_msg: Option<String>,
    own_id: String,
    own_name: String,
}

fn load_cache_into(cache: &cache::Cache, chats: &mut Vec<Chat>, folders: &mut Vec<Folder>, messages: &mut HashMap<String, Vec<Message>>) {
    *chats = cache.load_chats();
    *folders = cache.load_folders();
    messages.clear();
    for chat in chats.iter() {
        let loaded = cache.load_messages(&chat.id);
        if !loaded.is_empty() {
            messages.insert(chat.id.clone(), loaded);
        }
    }
}

fn init() -> State {
    // Startup-only loads, before the first frame: the Keychain session (if
    // any) picks the cache partition, then that partition fills the sidebar.
    let layout_check = std::env::var_os("OPENTEAMS_RUNE_CACHE_DIR").is_some_and(|v| !v.is_empty());
    let session = if layout_check {
        None
    } else {
        keychain::load_session().filter(|s| s.is_signed_in())
    };
    let cache_dir = match &session {
        Some(s) => cache::Cache::for_session(&s.account_id, &s.tenant_id),
        None => cache::Cache::unpartitioned(),
    };
    let mut chats = Vec::new();
    let mut folders = Vec::new();
    let mut messages = HashMap::new();
    load_cache_into(&cache_dir, &mut chats, &mut folders, &mut messages);
    let prefs = cache_dir.load_prefs().unwrap_or_default();
    let mut sidebar = PaneState::new(SIDEBAR_W);
    if prefs.sidebar_width > 0.0 {
        sidebar = sidebar.with_width(prefs.sidebar_width);
        sidebar.set_open(prefs.sidebar_open);
    }
    let mut inspector = PaneState::new(320.0).range(240.0, 480.0);
    if prefs.inspector_width > 0.0 {
        inspector = inspector.with_width(prefs.inspector_width);
        inspector.set_open(prefs.inspector_open);
    }
    let prefs_saved = cache::PanePrefs {
        sidebar_width: sidebar.width(),
        sidebar_open: sidebar.is_open(),
        inspector_width: inspector.width(),
        inspector_open: inspector.is_open(),
    };
    let selected = chats.first().map(|c| c.id.clone());
    let signed_in = session.is_some();
    let account_label = match &session {
        Some(s) if !s.display_name.is_empty() => s.display_name.clone(),
        Some(_) => "Signed in".to_string(),
        None => "Not signed in".to_string(),
    };
    let session_expiry = session
        .as_ref()
        .and_then(|s| s.csa_expiry.clone())
        .unwrap_or_else(|| "none".to_string());
    let own_id = session.as_ref().map(|s| s.account_id.clone()).unwrap_or_default();
    let own_name = session.as_ref().map(|s| s.display_name.clone()).unwrap_or_default();
    State {
        screen: Screen::Main,
        tab: InspectorTab::People,
        chats,
        folders,
        messages,
        selected,
        search_edit: TextEdit::new(""),
        inspect_edit: TextEdit::new(""),
        unread_only: false,
        signed_in,
        account_label,
        session_expiry,
        status: String::new(),
        session,
        cache: cache_dir,
        slot: NativeView::new(),
        fetch_rx: None,
        fetching: false,
        needs_fetch: signed_in,
        next_fetch_at: Instant::now(),
        sidebar,
        inspector,
        prefs_saved,
        pulses: HashMap::new(),
        fetch_failed: false,
        far_from_bottom: false,
        hover_msg: None,
        own_id,
        own_name,
    }
}

fn disconnect(s: &mut State) {
    let _ = keychain::delete_session();
    s.session = None;
    s.signed_in = false;
    s.account_label = "Not signed in".to_string();
    s.session_expiry = "none".to_string();
    s.cache = cache::Cache::unpartitioned();
    s.chats.clear();
    s.folders.clear();
    s.messages.clear();
    s.selected = None;
    s.needs_fetch = false;
    s.screen = Screen::Main;
    s.status = "Signed out.".to_string();
}

fn fixture_persona(s: &mut State) {
    s.session = None;
    s.signed_in = false;
    s.needs_fetch = false;
    s.account_label = "Alex Example".to_string();
    s.own_id = "fixture-oid".to_string();
    s.own_name = "Alex Example".to_string();
}

static SCENES: &[(&str, fn(&mut State))] = &[
    ("signed-out", |_| {}),
    ("populated", fixture_persona),
    ("collapsed", |s| {
        fixture_persona(s);
        s.sidebar.set_open(false);
    }),
    ("no-panel", |s| {
        fixture_persona(s);
        s.inspector.set_open(false);
    }),
    ("settings", |s| s.screen = Screen::Settings),
    ("signin", |s| s.screen = Screen::SignIn),
];

fn kit(dark: bool) -> &'static Kit {
    rune_theme_opencode::kit(dark)
}

fn small_button(label: &str, dark: bool, f: fn(&mut State)) -> El {
    Button::new(label.to_string())
        .build(kit(dark))
        .on_press(move |s: &mut State| f(s))
}

/// Display time: HH:MM out of an ISO arrival string, anything else as-is.
fn fmt_ts(raw: &str) -> String {
    if raw.len() >= 16 && raw.as_bytes().get(10) == Some(&b'T') {
        raw[11..16].to_string()
    } else {
        raw.to_string()
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn day_key(raw: &str) -> String {
    if raw.len() >= 10 && raw.as_bytes().get(4) == Some(&b'-') && raw.as_bytes().get(7) == Some(&b'-') {
        raw[..10].to_string()
    } else {
        String::new()
    }
}

fn day_diff(raw: &str) -> Option<i64> {
    let ms = client::arrival_ms(raw)? as i64;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as i64;
    Some(now_ms.div_euclid(86_400_000) - ms.div_euclid(86_400_000))
}

fn fmt_day(raw: &str) -> String {
    match day_diff(raw) {
        Some(0) => "Today".to_string(),
        Some(1) => "Yesterday".to_string(),
        _ => {
            let key = day_key(raw);
            let month: usize = key.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0);
            let day: u32 = key.get(8..10).and_then(|d| d.parse().ok()).unwrap_or(0);
            if (1..=12).contains(&month) && day > 0 {
                format!("{} {}, {}", MONTHS[month - 1], day, key.get(0..4).unwrap_or(""))
            } else {
                key
            }
        }
    }
}

fn fmt_detail(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    match day_diff(raw) {
        Some(0) => fmt_ts(raw),
        Some(1) => "Yesterday".to_string(),
        _ if !day_key(raw).is_empty() => fmt_day(raw),
        _ => fmt_ts(raw),
    }
}

fn initials(name: &str) -> String {
    let mut out = String::new();
    for word in name.split_whitespace().take(2) {
        if let Some(c) = word.chars().next() {
            out.extend(c.to_uppercase());
        }
        if out.chars().count() >= 2 {
            break;
        }
    }
    if out.is_empty() {
        "?".to_string()
    } else {
        out
    }
}

fn hue_for(name: &str) -> f32 {
    let mut h: u32 = 0;
    for b in name.bytes() {
        h = h.wrapping_mul(37).wrapping_add(b as u32);
    }
    (h % 360) as f32
}

fn avatar_el(name: &str, size: f32, k: &Kit) -> El {
    row()
        .size(size, size)
        .radius(if size <= 16.0 { 4.0 } else { size / 2.0 })
        .center()
        .fill(oklch(0.62, 0.12, hue_for(name)))
        .child(text(initials(name)).font(k.ty.small_medium).color(Color::WHITE))
}

fn is_own(s: &State, message: &Message) -> bool {
    (!s.own_id.is_empty() && (message.sender_id == s.own_id || message.sender_id.ends_with(&s.own_id)))
        || (!s.own_name.is_empty() && message.sender_name == s.own_name)
}

fn current_prefs(s: &State) -> cache::PanePrefs {
    cache::PanePrefs {
        sidebar_width: s.sidebar.width(),
        sidebar_open: s.sidebar.is_open(),
        inspector_width: s.inspector.width(),
        inspector_open: s.inspector.is_open(),
    }
}

fn chat_matches(chat: &Chat, query: &str, unread_only: bool) -> bool {
    if unread_only && !chat.unread {
        return false;
    }
    let q = query.trim().to_lowercase();
    q.is_empty()
        || chat.title.to_lowercase().contains(&q)
        || chat.preview.to_lowercase().contains(&q)
}

fn section_header(name: &str, t: &tok::Theme) -> El {
    row()
        .h(28.0)
        .px(8.0)
        .center_y()
        .child(text(name.to_string()).font(type_::SECTION).color(t.text_secondary).truncate())
}

enum Chunk {
    Md(String),
    Image(String),
}

fn body_chunks(message: &Message) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    let mut md = String::new();
    for block in html::blocks(&message.html) {
        match block {
            html::Block::Image(url) => {
                if !md.trim().is_empty() {
                    out.push(Chunk::Md(std::mem::take(&mut md)));
                }
                out.push(Chunk::Image(url));
            }
            html::Block::Para(t) => {
                if !md.is_empty() {
                    md.push_str("\n\n");
                }
                md.push_str(&t);
            }
            html::Block::Item(t) => {
                if !md.is_empty() {
                    md.push('\n');
                }
                md.push_str("- ");
                md.push_str(&t);
            }
            html::Block::Quote(t) => {
                if !md.is_empty() {
                    md.push_str("\n\n");
                }
                for line in t.lines() {
                    md.push_str("> ");
                    md.push_str(line);
                    md.push('\n');
                }
            }
            html::Block::Code(t) => {
                if !md.is_empty() {
                    md.push_str("\n\n");
                }
                md.push_str("```\n");
                md.push_str(t.trim_end_matches('\n'));
                md.push_str("\n```");
            }
        }
    }
    if !md.trim().is_empty() {
        out.push(Chunk::Md(md));
    }
    out
}

fn markdown_el(src: String, key: String, k: &Kit) -> El {
    Markdown::new(src)
        .selectable(true)
        .on_link_tx(|_s: &mut State, url: &str, tx: &mut Tx| {
            let _ = tx.open_url(url);
        })
        .build(k)
        .key(key)
        .w_full()
}

fn copy_button(message: &Message, k: &Kit) -> El {
    CopyButton::new(html::plain_text(&message.html))
        .control_size(ControlSize::Small)
        .build(k)
        .key(format!("copy-{}", message.id))
}

fn message_row(message: &Message, show_header: bool, own: bool, hovered: bool, t: &tok::Theme, k: &Kit) -> El {
    let name = if message.sender_name.is_empty() {
        "Unknown".to_string()
    } else {
        message.sender_name.clone()
    };
    let time = fmt_ts(&message.arrival);
    let mut chunks: Vec<El> = Vec::new();
    for (i, chunk) in body_chunks(message).iter().enumerate() {
        match chunk {
            Chunk::Md(src) => chunks.push(markdown_el(src.clone(), format!("md-{}-{i}", message.id), k)),
            Chunk::Image(url) => chunks.push(
                row()
                    .key(format!("img-{}-{i}", message.id))
                    .gap(8.0)
                    .center_y()
                    .child(el().w(120.0).h(72.0).radius(6.0).fill(t.control_track))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(text("Image").font(type_::BODY).color(t.text))
                            .child(text(url.clone()).font(type_::BODY).color(t.text_secondary).truncate()),
                    ),
            ),
        }
    }
    let reactions = if message.reactions.is_empty() {
        None
    } else {
        Some(row().gap(6.0).children(message.reactions.iter().map(|r| {
            let label = match r.key.as_str() {
                "like" => format!("\u{1f44d} {}", r.count),
                "heart" => format!("\u{2764}\u{fe0f} {}", r.count),
                "laugh" => format!("\u{1f602} {}", r.count),
                "surprised" => format!("\u{1f62e} {}", r.count),
                "angry" => format!("\u{1f620} {}", r.count),
                "sad" => format!("\u{1f622} {}", r.count),
                "fire" => format!("\u{1f525} {}", r.count),
                _ => format!("{} {}", r.key, r.count),
            };
            el()
                .key(format!("rx-{}-{}", message.id, r.key))
                .radius(10.0)
                .fill(t.control_track)
                .px(8.0)
                .py(2.0)
                .child(text(label).font(type_::BODY).color(t.text))
        })))
    };
    let id = message.id.clone();
    let root = if own {
        let mut bubble = col().key(format!("msg-{}", message.id)).gap(6.0).radius(12.0).fill(t.control_track).px(12.0).py(8.0).max_w(560.0);
        if show_header {
            let mut head = row().gap(8.0).center_y().justify_end().w_full().child(text(time).font(type_::BODY).color(t.text_secondary));
            if hovered {
                head = head.child(copy_button(message, k));
            }
            bubble = bubble.child(head);
        }
        bubble = bubble.children(chunks);
        if let Some(r) = reactions {
            bubble = bubble.child(r);
        }
        row().key(format!("row-{}", message.id)).w_full().justify_end().child(bubble)
    } else {
        let mut body = col().key(format!("msg-{}", message.id)).w_full().gap(6.0);
        if show_header {
            let mut head = row().gap(8.0).center_y().child(avatar_el(&name, 24.0, k))
                .child(text(name.clone()).font(type_::BODY).color(t.text))
                .child(text(time).font(type_::BODY).color(t.text_secondary).truncate());
            if hovered {
                head = head.child(copy_button(message, k));
            }
            body = body.child(head);
        }
        let mut inner = col().key(format!("body-{}", message.id)).w_full().gap(6.0);
        if !show_header {
            inner = inner.pl(32.0);
        }
        inner = inner.children(chunks);
        if let Some(r) = reactions {
            inner = inner.child(r);
        }
        body = body.child(inner);
        body
    };
    root.on_hover_change(move |st: &mut State, inside, tx: &mut Tx| {
        let want = if inside { Some(id.clone()) } else { None };
        if st.hover_msg != want {
            st.hover_msg = want;
            tx.instant();
        } else {
            tx.live_only();
        }
    })
}

fn action_row(label: &str, pressed: bool, t: &tok::Theme, f: fn(&mut State)) -> El {
    let ink = if pressed { t.text } else { t.text_secondary };
    let r = row()
        .key(format!("action-{label}"))
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover(if pressed { Color::TRANSPARENT } else { t.hover })
        .press(if pressed { Color::TRANSPARENT } else { t.press })
        .child(
            text(label.to_string())
                .font(ACTION_STYLE)
                .color(ink)
                .truncate(),
        )
        .role("button")
        .label(label.to_string())
        .on_press(move |s: &mut State| f(s));
    if pressed { r.fill(t.press) } else { r }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let k = kit(dark);
    let query = s.search_edit.text.clone();

    let in_folders: HashSet<&str> = s
        .folders
        .iter()
        .flat_map(|f| f.chat_ids.iter().map(|id| id.as_str()))
        .collect();
    let mut visible: Vec<&Chat> = Vec::new();
    let mut breaks: Vec<TabBreak> = Vec::new();
    for folder in &s.folders {
        let section: Vec<&Chat> = folder
            .chat_ids
            .iter()
            .filter_map(|id| s.chats.iter().find(|c| &c.id == id))
            .filter(|c| chat_matches(c, &query, s.unread_only))
            .collect();
        if !section.is_empty() {
            let name = if folder.name.is_empty() { "Folder".to_string() } else { folder.name.clone() };
            breaks.push(TabBreak::new(format!("folder-{}", folder.id), visible.len(), section_header(&name, &t), 28.0));
            visible.extend(section);
        }
    }
    let recent: Vec<&Chat> = s
        .chats
        .iter()
        .filter(|c| !in_folders.contains(c.id.as_str()))
        .filter(|c| chat_matches(c, &query, s.unread_only))
        .collect();
    if !recent.is_empty() {
        if !s.folders.is_empty() {
            breaks.push(TabBreak::new("recent", visible.len(), section_header("Recent", &t), 28.0));
        }
        visible.extend(recent);
    }
    let sidebar_body = TabStrip::new("chat-tabs", TabOrientation::Vertical)
        .label("Chats")
        .fill(t.bg)
        .active(s.selected.as_deref())
        .breaks(breaks)
        .tabs(visible.iter().map(|c| {
            let is_sel = s.selected.as_deref() == Some(c.id.as_str());
            let mut item = TabItem::new(c.id.clone(), c.title.clone())
                .closable(false)
                .avatar(avatar_el(&c.title, 16.0, k));
            if !c.preview.is_empty() {
                item = item.subtitle(html::one_line(&c.preview));
            }
            let detail_parts: Vec<String> = [
                if c.unread_count > 0 {
                    format!("{} unread", c.unread_count)
                } else if c.unread {
                    "Unread".to_string()
                } else {
                    String::new()
                },
                fmt_detail(&c.ts),
            ]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
            if !detail_parts.is_empty() {
                item = item.help_detail(detail_parts.join(" · "));
            }
            if let Some(seq) = s.pulses.get(&c.id).copied().filter(|n| *n > 0) {
                item = item.pulse(seq);
            }
            let status = if s.fetch_failed && is_sel {
                Some(TabItemStatus::Failed)
            } else if s.fetching && is_sel {
                Some(TabItemStatus::Busy)
            } else if c.unread {
                Some(TabItemStatus::Unread)
            } else {
                None
            };
            if status.is_some() {
                item = item.status(status);
            }
            item
        }))
        .on_select(|st: &mut State, id, _tx| {
            st.screen = Screen::Main;
            st.selected = Some(id.to_string());
            st.status.clear();
            st.far_from_bottom = false;
            st.hover_msg = None;
            st.needs_fetch = true;
        })
        .build(k)
        .key("chat-list")
        .w_full()
        .grow(1.0);

    let sidebar_contents = col()
        .key("sidebar-contents")
        .role("navigation")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .pb(10.0)
        .child(
            col()
                .key("actions")
                .w_full()
                .gap(3.0)
                .child(action_row("Sign in", s.screen == Screen::SignIn, &t, |s| {
                    s.screen = if s.screen == Screen::SignIn { Screen::Main } else { Screen::SignIn }
                }))
                .child(action_row("Settings", s.screen == Screen::Settings, &t, |s| {
                    s.screen = if s.screen == Screen::Settings { Screen::Main } else { Screen::Settings }
                })),
        )
        .child(el().key("tabs-gap").w_full().h(16.0))
        .child(
            TextInput::new(&s.search_edit)
                .placeholder("Search chats")
                .on_edit(|st: &mut State| &mut st.search_edit)
                .build(k)
                .key("chat-search")
                .w_full(),
        )
        .child(
            row()
                .key("unread-filter")
                .w_full()
                .mt(8.0)
                .px(8.0)
                .h(28.0)
                .center_y()
                .radius(6.0)
                .fill(if s.unread_only { t.control_track } else { Color::TRANSPARENT })
                .hover(t.hover)
                .child(text("Unread only").font(type_::BODY).color(t.text))
                .role("button")
                .label("Unread only")
                .on_press(|st: &mut State| st.unread_only = !st.unread_only),
        )
        .child(
            col()
                .key("sidebar-list")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .child(if s.chats.is_empty() {
                    col()
                        .gap(2.0)
                        .child(text("No chats yet.").font(type_::BODY).color(t.text_secondary))
                        .child(text("Sign in to load chats.").font(type_::BODY).color(t.text_secondary))
                } else {
                    sidebar_body
                }),
        )
        .child(if s.status.is_empty() {
            el()
        } else {
            text(s.status.clone()).font(type_::BODY).color(t.text_secondary).truncate()
        })
        .child(text(s.account_label.clone()).font(type_::BODY).color(t.text_secondary).truncate());
    let selected_chat = s.selected.as_ref().and_then(|id| s.chats.iter().find(|c| &c.id == id));
    let selected_messages: Vec<Message> = selected_chat
        .map(|c| s.messages.get(&c.id).cloned().unwrap_or_default())
        .unwrap_or_default();

    let inspector: Option<El> = if s.screen == Screen::Main && selected_chat.is_some() {
        let chat = selected_chat.unwrap();
        let tabs = row()
            .gap(6.0)
            .children(
                [
                    ("People", InspectorTab::People),
                    ("Search", InspectorTab::Search),
                    ("Shared", InspectorTab::Shared),
                ]
                .iter()
                .map(|(name, tab)| {
                    let on = s.tab == *tab;
                    row()
                        .key(format!("tab-{name}"))
                        .px(10.0)
                        .h(28.0)
                        .center_y()
                        .radius(6.0)
                        .fill(if on { t.control_track } else { Color::TRANSPARENT })
                        .child(
                            text(*name)
                                .font(type_::BODY)
                                .color(if on { t.text } else { t.text_secondary }),
                        )
                        .role("tab")
                        .label(*name)
                        .on_press(move |st: &mut State| st.tab = *tab)
                }),
            );
        let mut body = col().key("inspector-body").w_full().gap(6.0);
        let mut search_field: Option<El> = None;
        match s.tab {
            InspectorTab::People => {
                body = if chat.members.is_empty() {
                    body.child(text("No member list loaded for this chat.").font(type_::BODY).color(t.text_secondary))
                } else {
                    let mut seen_names = HashSet::new();
                    body.children(
                        chat.members
                            .iter()
                            .filter(|p| seen_names.insert(p.name.clone()))
                            .map(|p| text(p.name.clone()).font(type_::BODY).color(t.text).truncate()),
                    )
                };
            }
            InspectorTab::Search => {
                let q = s.inspect_edit.text.trim().to_lowercase();
                let hits: Vec<&Message> = selected_messages
                    .iter()
                    .filter(|m| {
                        q.is_empty()
                            || html::plain_text(&m.html).to_lowercase().contains(&q)
                            || m.sender_name.to_lowercase().contains(&q)
                    })
                    .collect();
                search_field = Some(
                    TextInput::new(&s.inspect_edit)
                        .placeholder("Search downloads")
                        .on_edit(|st: &mut State| &mut st.inspect_edit)
                        .build(k)
                        .key("inspect-search")
                        .w_full(),
                );
                body = body.children(hits.iter().map(|m| {
                        col()
                            .key(format!("hit-{}", m.id))
                            .gap(1.0)
                            .child(text(m.sender_name.clone()).font(type_::BODY).color(t.text).truncate())
                            .child(
                                text(html::one_line(&html::plain_text(&m.html)))
                                    .font(type_::BODY)
                                    .color(t.text_secondary)
                                    .truncate(),
                            )
                    }));
            }
            InspectorTab::Shared => {
                let mut seen = HashSet::new();
                let mut links: Vec<&domain::Link> = Vec::new();
                for m in &selected_messages {
                    for link in &m.links {
                        if seen.insert(link.url.clone()) {
                            links.push(link);
                        }
                    }
                }
                body = if links.is_empty() {
                    body.child(text("No links in loaded messages.").font(type_::BODY).color(t.text_secondary))
                } else {
                    body.children(links.iter().map(|l| {
                        col()
                            .key(format!("link-{}", l.url))
                            .gap(1.0)
                            .child(text(l.text.clone()).font(type_::BODY).color(t.text).truncate())
                            .child(text(l.url.clone()).font(type_::BODY).color(t.text_secondary).truncate())
                    }))
                };
            }
        }
        Some(
            col()
                .key("inspector")
                .w_full()
                .h_full()
                .gap(10.0)
                .px(16.0)
                .py(16.0)
                .child(tabs)
                .child(el().w_full().h(2.0).radius(1.0).fill(accent))
                .child(search_field.unwrap_or_else(el))
                .child(
                    col()
                        .key("inspector-scroll")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(body)
                        .scroll_bar_styled(ScrollBarStyle::from_kit(k)),
                ),
        )
    } else {
        None
    };

    let detail = match s.screen {
        Screen::Settings => col()
            .key("settings")
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .gap(10.0)
            .px(24.0)
            .py(24.0)
            .child(text(format!("Account: {}", s.account_label)).font(type_::BODY).color(t.text))
            .child(
                text(format!("Session expiry: {}", s.session_expiry))
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                text("Live mode is read plus mark-read. Sending is not in version 1.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                row()
                    .gap(8.0)
                    .child(small_button("Back to chats", dark, |st| st.screen = Screen::Main))
                    .child(small_button("Sign in", dark, |st| st.screen = Screen::SignIn))
                    .child(if s.signed_in {
                        small_button("Disconnect", dark, disconnect)
                    } else {
                        el()
                    }),
            )
            .child(text(s.status.clone()).font(type_::BODY).color(t.text_secondary)),
        Screen::SignIn => col()
            .key("signin")
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .gap(10.0)
            .px(24.0)
            .py(24.0)
            .child(
                text(SIGNIN_NOTE)
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                el()
                    .key("signin-slot")
                    .w_full()
                    .h(360.0)
                    .radius(6.0)
                    .fill(t.control_track)
                    .native_view(&s.slot),
            )
            .child(text(s.status.clone()).font(type_::BODY).color(t.text_secondary))
            .child(
                row()
                    .gap(8.0)
                    .child(small_button("Back to chats", dark, |st| st.screen = Screen::Main))
                    .child(small_button("Settings", dark, |st| st.screen = Screen::Settings)),
            ),
        Screen::Main => match selected_chat {
            None => col()
                .key("empty-detail")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .center()
                .gap(12.0)
                .child(text("Select a chat").font(type_::TITLE).color(t.text))
                .child(
                    text("Chats appear here after you sign in.")
                        .font(type_::BODY)
                        .color(t.text_secondary),
                )
                .child(small_button("Sign in", dark, |st| st.screen = Screen::SignIn)),
            Some(chat) => {
                let names: Vec<&str> = chat
                    .members
                    .iter()
                    .map(|p| p.name.as_str())
                    .filter(|n| !n.is_empty())
                    .collect();
                let subtitle = if names.is_empty() {
                    String::new()
                } else {
                    names.join(", ")
                };
                let mut rows: Vec<El> = Vec::new();
                let mut last_day = String::new();
                for (i, m) in selected_messages.iter().enumerate() {
                    let day = day_key(&m.arrival);
                    if !day.is_empty() && day != last_day {
                        rows.push(
                            row()
                                .key(format!("day-{day}"))
                                .w_full()
                                .center()
                                .child(
                                    el()
                                        .radius(10.0)
                                        .fill(t.control_track)
                                        .px(10.0)
                                        .py(3.0)
                                        .child(text(fmt_day(&m.arrival)).font(type_::BODY).color(t.text_secondary)),
                                ),
                        );
                        last_day = day.clone();
                    }
                    let own = is_own(s, m);
                    let show_header = match selected_messages.get(i.wrapping_sub(1)).filter(|_| i > 0) {
                        None => true,
                        Some(p) => {
                            let same_sender = (!m.sender_id.is_empty() && p.sender_id == m.sender_id)
                                || (m.sender_id.is_empty() && !m.sender_name.is_empty() && p.sender_name == m.sender_name);
                            !same_sender || is_own(s, p) != own || day_key(&p.arrival) != day
                        }
                    };
                    rows.push(message_row(m, show_header, own, s.hover_msg.as_deref() == Some(m.id.as_str()), &t, k));
                }
                if selected_messages.is_empty() && s.fetching {
                    rows.push(
                        row()
                            .key("working")
                            .w_full()
                            .center()
                            .gap(8.0)
                            .center_y()
                            .child(Spinner::new().build(k))
                            .child(text("Loading messages").font(type_::BODY).color(t.text_secondary)),
                    );
                }
                let timeline = col()
                    .key("timeline")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .padding(8.0)
                    .gap(14.0)
                    .scroll(ScrollSpec { stick_bottom: true })
                    .on_scroll_tail_gap_if(120.0, |st: &mut State, far: bool| {
                        let changed = st.far_from_bottom != far;
                        st.far_from_bottom = far;
                        changed
                    })
                    .children(rows)
                    .scroll_bar_styled(ScrollBarStyle::from_kit(k));
                let mut wrap = el().key("timeline-wrap").w_full().grow(1.0).min_h(0.0).child(timeline);
                if s.far_from_bottom {
                    if let Some(last) = selected_messages.last() {
                        let key = format!("msg-{}", last.id);
                        wrap = wrap.child(
                            row()
                                .key("jump-latest")
                                .pin(None, None, Some(16.0), Some(16.0))
                                .h(28.0)
                                .px(12.0)
                                .center_y()
                                .radius(14.0)
                                .fill(t.card)
                                .border(1.0, t.card_border)
                                .box_shadow(Shadow { y: 2.0, blur: 6.0, color: t.shadow_soft, ..Shadow::default() })
                                .child(text("Latest").font(type_::BODY).color(t.text))
                                .role("button")
                                .label("Jump to latest")
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    let _ = &st;
                                    tx.scroll_into_view(key.clone());
                                }),
                        );
                    }
                }
                col()
                    .key("conversation")
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .gap(8.0)
                    .px(20.0)
                    .py(16.0)
                    .child(text(subtitle).font(type_::BODY).color(t.text_secondary).truncate())
                    .child(wrap)
            }
        },
    };

    let toolbar_title = match s.screen {
        Screen::Settings => "Settings".to_string(),
        Screen::SignIn => "Sign in to Teams".to_string(),
        Screen::Main => selected_chat
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "OpenTeams".to_string()),
    };
    let mut toolbar = Toolbar::new().title(toolbar_title);
    if s.screen == Screen::Main && selected_chat.is_some() {
        toolbar = toolbar.trailing(
            IconButton::new(&shell::INSPECTOR)
                .variant(IconButtonVariant::GhostMuted)
                .expanded(s.inspector.is_open())
                .label(if s.inspector.is_open() { "Hide inspector" } else { "Show inspector" })
                .shortcut("⌘⌥B")
                .on_press(|st: &mut State| st.inspector.toggle())
                .build(k)
                .key("inspector-toggle"),
        );
    }
    let any_unread = s.chats.iter().any(|c| c.unread);
    let mut split = SplitView::new(detail)
        .sidebar(&s.sidebar, |st: &mut State| &mut st.sidebar, sidebar_contents)
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_padding(INSET_START, INSET_END)
        .sidebar_toggle(
            SidebarToggle::new()
                .size(ControlSize::Large)
                .past_lights(16.0)
                .edge(18.0)
                .gap(4.0)
                .in_header()
                .unread(any_unread),
        )
        .pane_motion(PaneMotion::new().spring(Spring::new(0.3, 0.0)).scale_with_width(480.0, 0.15, 0.3).fade_tail(0.15))
        .sidebar_peek(
            SidebarPeek::new()
                .edge(16.0, Duration::from_millis(40))
                .toggle_delay(Duration::from_millis(80))
                .below(56.0)
                .hold(15.0, Duration::from_millis(100))
                .spring(Spring::new(0.18, 0.0)),
        )
        .reduced_motion(cx.is_reduced_motion());
    if let Some(ins) = inspector {
        split = split.inspector(&s.inspector, |st: &mut State| &mut st.inspector, ins);
    }
    split.build(k)
}

fn on_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if shell::is_sidebar_toggle(ev) {
        s.sidebar.toggle();
        return true;
    }
    if (ev.is_command('b') && ev.mods.alt) || (ev.is_command('r') && ev.mods.shift) {
        s.inspector.toggle();
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        let was_peeking = s.sidebar.is_peeking();
        s.sidebar.end_peek();
        return was_peeking;
    }
    false
}

fn main() {
    let chrome = Chrome { full_size_content: true, traffic_lights: Some((16.0, 25.0)), drag_regions: true };
    rune::App::new(AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        on_key: Some(on_key),
        scenes: SCENES,
        poll: Some(poll),
        ..AppSpec::new("OpenTeams", (1280.0, 800.0), init, view)
    })
    .chrome(chrome)
    .run();
}

enum FetchMsg {
    Loaded {
        chats: Vec<Chat>,
        folders: Vec<Folder>,
        messages: Option<(String, Vec<Message>)>,
        marked: Option<String>,
        session: Option<Session>,
    },
    Failed(String),
}

fn fetch_once(
    session: &Session,
    cache: &cache::Cache,
    selected: Option<String>,
) -> Result<FetchMsg, String> {
    let client = client::HttpTeamsRead::new(session.clone());
    let (mut chats, _cont) = client.chats(None)?;
    let folders = client.folders()?;
    for chat in chats.iter_mut() {
        chat.folder_id = folders
            .iter()
            .find(|f| f.chat_ids.contains(&chat.id))
            .map(|f| f.id.clone());
    }
    let mut messages = None;
    let mut marked = None;
    if let Some(chat_id) = &selected {
        let (msgs, _tok) = client.messages(chat_id, None)?;
        let is_unread = chats.iter().any(|c| &c.id == chat_id && c.unread);
        if is_unread {
            if let Some(latest) = msgs
                .iter()
                .max_by_key(|m| client::arrival_ms(&m.arrival).unwrap_or(0))
            {
                if client.mark_read(chat_id, latest).is_ok() {
                    marked = Some(chat_id.clone());
                    for c in chats.iter_mut() {
                        if &c.id == chat_id {
                            c.unread = false;
                            c.unread_count = 0;
                        }
                    }
                }
            }
        }
        let _ = cache.save_messages(chat_id, &msgs);
        messages = Some((chat_id.clone(), msgs));
    }
    let _ = cache.save_chats(&chats);
    let _ = cache.save_folders(&folders);
    Ok(FetchMsg::Loaded {
        chats,
        folders,
        messages,
        marked,
        session: None,
    })
}

fn run_fetch(
    session: Session,
    cache: cache::Cache,
    selected: Option<String>,
) -> FetchMsg {
    match fetch_once(&session, &cache, selected.clone()) {
        Ok(msg) => msg,
        Err(e) if e.contains("HTTP 401") || e.contains("HTTP 403") => {
            match client::renew_session(&session) {
                Ok(renewed) => {
                    let _ = keychain::save_session(&renewed);
                    match fetch_once(&renewed, &cache, selected) {
                        Ok(mut msg) => {
                            if let FetchMsg::Loaded { session, .. } = &mut msg {
                                *session = Some(renewed);
                            }
                            msg
                        }
                        Err(e2) => FetchMsg::Failed(format!("{e}; retry: {e2}")),
                    }
                }
                Err(re) => FetchMsg::Failed(format!("{e}; renewal: {re}")),
            }
        }
        Err(e) => FetchMsg::Failed(e),
    }
}

fn spawn_fetch(s: &mut State) {
    let Some(session) = s.session.clone() else { return };
    let (tx, rx) = channel();
    s.fetch_rx = Some(rx);
    s.fetching = true;
    s.fetch_failed = false;
    let cache = s.cache.clone();
    let selected = s.selected.clone();
    std::thread::spawn(move || {
        let _ = tx.send(run_fetch(session, cache, selected));
    });
}

fn apply_signin(s: &mut State, session: Session) {
    match keychain::save_session(&session) {
        Ok(()) => s.status = "Signed in. Loading your chats.".to_string(),
        Err(e) => s.status = format!("Signed in, but Keychain save failed: {e}"),
    }
    s.account_label = if session.display_name.is_empty() {
        "Signed in".to_string()
    } else {
        session.display_name.clone()
    };
    s.session_expiry = session.csa_expiry.clone().unwrap_or_else(|| "unknown".to_string());
    s.cache = cache::Cache::for_session(&session.account_id, &session.tenant_id);
    let mut chats = Vec::new();
    let mut folders = Vec::new();
    let mut messages = HashMap::new();
    load_cache_into(&s.cache, &mut chats, &mut folders, &mut messages);
    s.chats = chats;
    s.folders = folders;
    s.messages = messages;
    if s.selected.is_none() {
        s.selected = s.chats.first().map(|c| c.id.clone());
    }
    s.session = Some(session.clone());
    s.own_id = session.account_id.clone();
    s.own_name = session.display_name.clone();
    s.signed_in = true;
    s.screen = Screen::Main;
    s.needs_fetch = true;
    s.next_fetch_at = Instant::now();
}

/// Poll hook: drives the sign-in scrape every 2 seconds while its panel is
/// open, drains worker fetch results, and kicks a refresh every 15 seconds
/// or on selection change. Returns true only when visible state changed.
fn poll(s: &mut State, _dt: f64, _tx: &mut rune::Tx) -> bool {
    let mut changed = false;

    if s.screen == Screen::SignIn && s.session.is_none() {
        signin::ensure_attached(&s.slot);
        if let Some(session) = signin::poll_scrape(&s.slot) {
            apply_signin(s, session);
            changed = true;
        }
    }

    if let Some(rx) = s.fetch_rx.take() {
        match rx.try_recv() {
            Ok(FetchMsg::Loaded {
                chats,
                folders,
                messages,
                marked,
                session,
            }) => {
                if let Some(renewed) = session {
                    s.session = Some(renewed);
                }
                let was_unread: HashSet<String> = s.chats.iter().filter(|c| c.unread).map(|c| c.id.clone()).collect();
                s.chats = chats;
                for c in &s.chats {
                    if c.unread && !was_unread.contains(&c.id) && s.selected.as_deref() != Some(c.id.as_str()) {
                        *s.pulses.entry(c.id.clone()).or_insert(0) += 1;
                    }
                }
                s.folders = folders;
                if let Some((chat_id, msgs)) = messages {
                    s.messages.insert(chat_id, msgs);
                }
                if marked.is_some() {
                    s.status = "Marked read.".to_string();
                } else {
                    s.status.clear();
                }
                s.fetching = false;
                s.fetch_failed = false;
                s.needs_fetch = false;
                s.next_fetch_at = Instant::now() + Duration::from_secs(15);
                changed = true;
            }
            Ok(FetchMsg::Failed(e)) => {
                s.status = format!("Refresh failed: {e}");
                s.fetching = false;
                s.fetch_failed = true;
                s.next_fetch_at = Instant::now() + Duration::from_secs(15);
                changed = true;
            }
            Err(TryRecvError::Empty) => {
                s.fetch_rx = Some(rx);
            }
            Err(TryRecvError::Disconnected) => {
                s.fetching = false;
                s.next_fetch_at = Instant::now() + Duration::from_secs(15);
            }
        }
    }

    if s.session.is_some() && !s.fetching && (s.needs_fetch || Instant::now() >= s.next_fetch_at) {
        spawn_fetch(s);
    }

    let cur_prefs = current_prefs(s);
    if cur_prefs != s.prefs_saved {
        let _ = s.cache.save_prefs(&cur_prefs);
        s.prefs_saved = cur_prefs;
    }

    changed
}

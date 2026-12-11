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

use teams_core::{cache, client, domain, emoji, html, keychain, notify, signin};

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, mpsc::{Receiver, Sender, TryRecvError, channel}};
use std::time::{Duration, Instant};

use rune::tok::{self, type_};
use rune::{Anim, AppSpec, Chrome, Color, Cursor, Cx, El, Icon, Key, KeyEvent, MotionIntent, NativeView, Pixels, PointerPress, ScrollSpec, Shadow, Spring, SpringPair, SurfaceFit, TextEdit, TextStyle, Transition, Tx, WindowSpec, col, el, icon, oklch, row, text};
use rune_kit::shell::{self, PaneMotion, PaneState, SidebarPeek, SidebarToggle, SplitView, TabBreak, TabDragState, TabItem, TabItemStatus, TabOrientation, TabOverflow, TabReorder, TabStrip, TabTearOut, TearOutSpec, Toolbar};
use rune_theme_opencode::icons as ic;
use rune_kit::{Button, ControlSize, CopyButton, ImageZoom, Kit, Markdown, MarkdownStyle, Menu, MenuItem, Preview, ScrollBar, ScrollBarStyle, Spinner, TextInput, context_menu};

use client::TeamsRead;
use domain::{Chat, Folder, Message, Person, Session};

/// Docked sidebar width (`SIDEBAR_W` in opencode-rune).
const SIDEBAR_W: f32 = 240.0;
/// Sidebar content insets (`--sidebar-inset-start` and `--sidebar-inset-end`).
const INSET_START: f32 = 11.0;
const INSET_END: f32 = 3.0;
#[cfg(target_os = "macos")]
const SIGNIN_NOTE: &str = "The page below is the real Microsoft sign-in.";
#[cfg(not(target_os = "macos"))]
const SIGNIN_NOTE: &str = "The embedded Teams sign-in page is macOS only in version 1. This build has no other sign-in path yet.";
/// Sidebar action row text (`text-[13px] leading-[var(--line-height-compact)]`).
const ACTION_STYLE: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);
const CONTENT_W: f32 = 696.0;
const BUBBLE_MAX: f32 = 570.5;
const COMPOSER_MAX_H: f32 = 180.0;
const COMPOSER_RADIUS: f32 = 10.0;
const PROMPT_STYLE: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0);
const PROMPT_META: TextStyle = TextStyle::new(12.0, 440.0).lh(18.0).tracking(0.05);
const MENU_INSET: f32 = 8.0 + (21.0 - 20.0) / 2.0;
const RHYTHM_S: f32 = 16.0;
const RHYTHM_L: f32 = 32.0;
const MD_FONT: TextStyle = TextStyle::new(14.0, 440.0).lh(22.4);
const BUBBLE_FONT: TextStyle = TextStyle::new(14.0, 440.0).lh(21.0);
const CODE_FONT: TextStyle = TextStyle::new(13.0, 440.0).mono().lh(20.0);
const MD_HEADINGS: [TextStyle; 4] = [
    TextStyle::new(17.0, 600.0).lh(25.5),
    TextStyle::new(15.0, 600.0).lh(22.5),
    TextStyle::new(14.0, 670.0).lh(21.0),
    TextStyle::new(14.0, 530.0).lh(21.0),
];
const BUBBLE_HEADINGS: [TextStyle; 4] = [
    TextStyle::new(15.0, 670.0).lh(21.0),
    TextStyle::new(14.0, 670.0).lh(21.0),
    TextStyle::new(14.0, 600.0).lh(21.0),
    TextStyle::new(13.0, 600.0).lh(21.0),
];
const DIVIDER_FONT: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);
static ARROW_DOWN_LEGACY: Icon = Icon {
    name: "arrow-down",
    view: 16.0,
    body: r#"<path d="M12.3333 8.66665L8 13L3.66667 8.66665M8 12.6667V2.83332" stroke="currentColor" stroke-linecap="square"/>"#,
};
const QUICK_REACTIONS: [(&str, &str); 7] = [
    ("like", "Like"),
    ("heart", "Love"),
    ("laugh", "Laugh"),
    ("surprised", "Surprised"),
    ("sad", "Sad"),
    ("angry", "Angry"),
    ("fire", "Fire"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Welcome,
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

impl InspectorTab {
    const ALL: [InspectorTab; 3] = [InspectorTab::People, InspectorTab::Search, InspectorTab::Shared];

    fn id(&self) -> &'static str {
        match self {
            InspectorTab::People => "people",
            InspectorTab::Search => "search",
            InspectorTab::Shared => "shared",
        }
    }

    fn name(&self) -> &'static str {
        match self {
            InspectorTab::People => "People",
            InspectorTab::Search => "Search",
            InspectorTab::Shared => "Shared",
        }
    }

    fn icon(&self) -> &'static rune::Icon {
        match self {
            InspectorTab::People => &ic::BULLET_LIST,
            InspectorTab::Search => &ic::MAGNIFYING_GLASS,
            InspectorTab::Shared => &ic::OUTLINE_SHARE,
        }
    }

    fn from_id(id: &str) -> Option<InspectorTab> {
        InspectorTab::ALL.into_iter().find(|t| t.id() == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SharedTab {
    All,
    Files,
    Links,
    Media,
}

fn toggle_mentions(s: &mut State) {
    s.quick_mentions = !s.quick_mentions;
}

fn toggle_saved(s: &mut State) {
    s.quick_saved = !s.quick_saved;
}

struct ImageViewing {
    strip: Vec<(String, String)>,
    at: usize,
}

impl ImageViewing {
    fn place(&self) -> Option<&(String, String)> {
        self.strip.get(self.at)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ViewSort {
    Manual,
    Updated,
    Attention,
}

#[derive(Clone, Copy, PartialEq)]
enum ViewGrouping {
    Sections,
    Status,
    Flat,
}

#[derive(Clone)]
enum PaletteEntry {
    Chat(String),
    Command(&'static str, String),
}

struct State {
    screen: Screen,
    tab: InspectorTab,
    inspector_tabs: Vec<InspectorTab>,
    inspector_tab_drag: TabDragState,
    inspector_menu: Option<(InspectorTab, PointerPress)>,
    inspector_add_open: bool,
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
    parsed: HashMap<String, ParsedMessage>,
    scan_key: Option<(String, u64)>,
    msg_menu: Option<String>,
    emoji_open: bool,
    own_id: String,
    own_name: String,
    images: HashMap<String, Pixels>,
    image_failed: HashSet<String>,
    image_pending: HashSet<String>,
    image_queue: VecDeque<String>,
    image_inflight: u32,
    viewing: Option<ImageViewing>,
    zoom: ImageZoom,
    media_tx: Sender<MediaMsg>,
    media_rx: Receiver<MediaMsg>,
    skype_cred: Arc<Mutex<Option<client::SkypeCred>>>,
    shared: HashMap<String, Vec<domain::SharedItem>>,
    shared_failed: HashSet<String>,
    shared_loading: HashSet<String>,
    shared_tab: SharedTab,
    shared_edit: TextEdit,
    shared_tx: Sender<SharedMsg>,
    shared_rx: Receiver<SharedMsg>,
    teams: Vec<domain::TeamSection>,
    hierarchy_started: bool,
    hierarchy_tx: Sender<HierarchyMsg>,
    hierarchy_rx: Receiver<HierarchyMsg>,
    quick_mentions: bool,
    quick_saved: bool,
    collapsed_sections: HashSet<String>,
    chat_menu: Option<(String, PointerPress)>,
    avatar_scan: Option<u64>,
    search_server: bool,
    server_hits: Vec<domain::SearchHit>,
    server_loading: bool,
    server_error: String,
    server_query_done: String,
    search_last_text: String,
    search_changed_at: Instant,
    search_tx: Sender<SearchMsg>,
    search_rx: Receiver<SearchMsg>,
    pinned_chats: HashSet<String>,
    chat_order: Vec<String>,
    tab_drag: TabDragState,
    notif_seen: HashMap<String, (String, i64)>,
    notif_seeded: bool,
    notif_seeded_at_ms: i64,
    notifications_enabled: bool,
    secondary: bool,
    badge_value: Option<String>,
    composer_edit: TextEdit,
    editing_id: Option<String>,
    replying_to: Option<Message>,
    write_inflight: bool,
    write_tx: Sender<WriteMsg>,
    write_rx: Receiver<WriteMsg>,
    signin_started_at: Instant,
    signin_timed_out: bool,
    view_sort: ViewSort,
    view_grouping: ViewGrouping,
    hide_muted: bool,
    hidden_until_reply: HashMap<String, String>,
    archived_chats: HashSet<String>,
    manual_unread: HashSet<String>,
    mark_read_queue: VecDeque<(String, Message)>,
    restore_stack: Vec<String>,
    palette_open: bool,
    palette_edit: TextEdit,
    palette_index: usize,
    view_menu_open: bool,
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
    let mut inspector_tabs: Vec<InspectorTab> = Vec::new();
    match &prefs.inspector_tabs {
        None => inspector_tabs.extend(InspectorTab::ALL),
        Some(ids) => {
            for id in ids {
                if let Some(tab) = InspectorTab::from_id(id) {
                    if !inspector_tabs.contains(&tab) {
                        inspector_tabs.push(tab);
                    }
                }
            }
        }
    }
    let tab = InspectorTab::from_id(&prefs.inspector_tab)
        .filter(|t| inspector_tabs.contains(t))
        .or_else(|| inspector_tabs.first().copied())
        .unwrap_or(InspectorTab::People);
    let prefs_saved = cache::PanePrefs {
        sidebar_width: sidebar.width(),
        sidebar_open: sidebar.is_open(),
        inspector_width: inspector.width(),
        inspector_open: inspector.is_open(),
        pinned_chats: prefs.pinned_chats.clone(),
        collapsed_sections: prefs.collapsed_sections.clone(),
        chat_order: prefs.chat_order.clone(),
        notifications_enabled: prefs.notifications_enabled,
        inspector_tabs: Some(inspector_tabs.iter().map(|t| t.id().to_string()).collect()),
        inspector_tab: tab.id().to_string(),
        view_sort: prefs.view_sort.clone(),
        view_grouping: prefs.view_grouping.clone(),
        hide_muted: prefs.hide_muted,
        hidden_chats: prefs.hidden_chats.clone(),
        archived_chats: prefs.archived_chats.clone(),
        manual_unread: prefs.manual_unread.clone(),
    };
    let view_sort = match prefs.view_sort.as_str() {
        "updated" => ViewSort::Updated,
        "attention" => ViewSort::Attention,
        _ => ViewSort::Manual,
    };
    let view_grouping = match prefs.view_grouping.as_str() {
        "status" => ViewGrouping::Status,
        "flat" => ViewGrouping::Flat,
        _ => ViewGrouping::Sections,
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
    let (media_tx, media_rx) = channel();
    let (shared_tx, shared_rx) = channel();
    let (hierarchy_tx, hierarchy_rx) = channel();
    let (search_tx, search_rx) = channel();
    let (write_tx, write_rx) = channel();
    State {
        screen: if signed_in { Screen::Main } else { Screen::Welcome },
        tab,
        inspector_tabs,
        inspector_tab_drag: TabDragState::new(),
        inspector_menu: None,
        inspector_add_open: false,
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
        parsed: HashMap::new(),
        scan_key: None,
        msg_menu: None,
        emoji_open: false,
        own_id,
        own_name,
        images: HashMap::new(),
        image_failed: HashSet::new(),
        image_pending: HashSet::new(),
        image_queue: VecDeque::new(),
        image_inflight: 0,
        viewing: None,
        zoom: ImageZoom::new(),
        media_tx,
        media_rx,
        skype_cred: Arc::new(Mutex::new(None)),
        shared: HashMap::new(),
        shared_failed: HashSet::new(),
        shared_loading: HashSet::new(),
        shared_tab: SharedTab::All,
        shared_edit: TextEdit::new(""),
        shared_tx,
        shared_rx,
        teams: Vec::new(),
        hierarchy_started: false,
        hierarchy_tx,
        hierarchy_rx,
        quick_mentions: false,
        quick_saved: false,
        collapsed_sections: prefs.collapsed_sections.iter().cloned().collect(),
        chat_menu: None,
        avatar_scan: None,
        search_server: false,
        server_hits: Vec::new(),
        server_loading: false,
        server_error: String::new(),
        server_query_done: String::new(),
        search_last_text: String::new(),
        search_changed_at: Instant::now(),
        search_tx,
        search_rx,
        pinned_chats: prefs.pinned_chats.iter().cloned().collect(),
        chat_order: prefs.chat_order.clone(),
        tab_drag: TabDragState::new(),
        notif_seen: HashMap::new(),
        notif_seeded: false,
        notif_seeded_at_ms: 0,
        notifications_enabled: prefs.notifications_enabled,
        secondary: false,
        badge_value: None,
        composer_edit: TextEdit::new(""),
        editing_id: None,
        replying_to: None,
        write_inflight: false,
        write_tx,
        write_rx,
        signin_started_at: Instant::now(),
        signin_timed_out: false,
        view_sort,
        view_grouping,
        hide_muted: prefs.hide_muted,
        hidden_until_reply: prefs.hidden_chats.iter().cloned().collect(),
        archived_chats: prefs.archived_chats.iter().cloned().collect(),
        manual_unread: prefs.manual_unread.iter().cloned().collect(),
        mark_read_queue: VecDeque::new(),
        restore_stack: Vec::new(),
        palette_open: false,
        palette_edit: TextEdit::new(""),
        palette_index: 0,
        view_menu_open: false,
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
    s.teams.clear();
    s.hierarchy_started = false;
    s.quick_mentions = false;
    s.quick_saved = false;
    s.collapsed_sections.clear();
    s.chat_menu = None;
    s.avatar_scan = None;
    s.pinned_chats.clear();
    s.chat_order.clear();
    s.inspector_menu = None;
    s.inspector_add_open = false;
    s.viewing = None;
    s.notif_seen.clear();
    s.notif_seeded = false;
    notify::set_badge(None);
    s.badge_value = None;
    s.selected = None;
    s.needs_fetch = false;
    s.screen = Screen::Welcome;
    s.signin_timed_out = false;
    s.signin_started_at = Instant::now();
    s.status = "Signed out.".to_string();
}

const SIGNIN_WAITING: &str = "Waiting for Microsoft sign-in in the page below. Finish signing in there and this screen continues on its own.";

fn start_signin(s: &mut State) {
    s.screen = Screen::SignIn;
    s.signin_started_at = Instant::now();
    s.signin_timed_out = false;
    s.status = SIGNIN_WAITING.to_string();
}

fn retry_signin(s: &mut State) {
    signin::reload(&s.slot);
    s.signin_started_at = Instant::now();
    s.signin_timed_out = false;
    s.status = SIGNIN_WAITING.to_string();
}

fn cancel_signin(s: &mut State) {
    s.screen = if s.signed_in { Screen::Main } else { Screen::Welcome };
    s.signin_timed_out = false;
    if s.signed_in {
        s.status.clear();
    } else {
        s.status = "Sign-in cancelled.".to_string();
    }
}

fn fixture_persona(s: &mut State) {
    s.session = None;
    s.signed_in = false;
    s.screen = Screen::Main;
    s.needs_fetch = false;
    s.account_label = "Alex Example".to_string();
    s.own_id = "fixture-oid".to_string();
    s.own_name = "Alex Example".to_string();
}

fn fixture_pixels(width: u32, height: u32, top: [u8; 3], bottom: [u8; 3]) -> Pixels {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let mix = if height > 1 { y as f32 / (height - 1) as f32 } else { 0.0 };
        for x in 0..width {
            let shade = (x as f32 / width.max(1) as f32 * 40.0) as u8;
            rgba.push(((top[0] as f32 + (bottom[0] as f32 - top[0] as f32) * mix) as u8).saturating_add(shade / 8));
            rgba.push(((top[1] as f32 + (bottom[1] as f32 - top[1] as f32) * mix) as u8).saturating_add(shade / 8));
            rgba.push(((top[2] as f32 + (bottom[2] as f32 - top[2] as f32) * mix) as u8).saturating_add(shade / 8));
            rgba.push(255);
        }
    }
    let px = Pixels::new();
    px.set(width, height, rgba);
    px
}

fn fixture_images(s: &mut State, open: bool) {
    fixture_persona(s);
    let chat_id = "fixture-images".to_string();
    let a = "https://fixture.invalid/images/hero.png".to_string();
    let b = "https://fixture.invalid/images/second.png".to_string();
    let c = "https://fixture.invalid/images/third.png".to_string();
    s.chats = vec![Chat {
        id: chat_id.clone(),
        title: "Verify Team Chat".to_string(),
        members: vec![
            domain::Person { id: "fixture-oid".to_string(), name: "Alex Example".to_string() },
            domain::Person { id: "sam".to_string(), name: "Sam Sample".to_string() },
        ],
        ..Default::default()
    }];
    s.folders.clear();
    s.selected = Some(chat_id.clone());
    let html = format!("<p>Screenshots attached</p><p><img src=\"{a}\"><img src=\"{b}\"><img src=\"{c}\"></p>");
    let message = Message {
        id: "fixture-img-msg".to_string(),
        chat_id: chat_id.clone(),
        sender_name: "Sam Sample".to_string(),
        sender_id: "sam".to_string(),
        html,
        arrival: "2026-12-11T09:00:00".to_string(),
        ..Default::default()
    };
    s.messages.insert(chat_id.clone(), vec![message]);
    s.images.insert(a.clone(), fixture_pixels(800, 600, [61, 90, 115], [22, 34, 46]));
    s.images.insert(b.clone(), fixture_pixels(600, 600, [107, 74, 58], [76, 51, 40]));
    s.images.insert(c.clone(), fixture_pixels(900, 500, [70, 95, 80], [30, 45, 38]));
    s.image_failed.clear();
    s.image_pending.clear();
    s.image_queue.clear();
    if open {
        let strip = chat_image_strip(s, s.messages.get(&chat_id).cloned().unwrap_or_default().as_slice());
        s.zoom.reset();
        s.viewing = Some(ImageViewing { strip, at: 0 });
    } else {
        s.viewing = None;
    }
}

fn fixture_call(s: &mut State) {
    fixture_persona(s);
    let chat_id = "fixture-call".to_string();
    s.chats = vec![Chat {
        id: chat_id.clone(),
        title: "Verify Team Chat".to_string(),
        members: vec![
            domain::Person { id: "fixture-oid".to_string(), name: "Alex Example".to_string() },
            domain::Person { id: "sam".to_string(), name: "Sam Sample".to_string() },
        ],
        ..Default::default()
    }];
    s.folders.clear();
    s.selected = Some(chat_id.clone());
    let meeting = "<meetingDetails><meetingDetails><organizerUpn>sam@example.invalid</organizerUpn><meetingType>Scheduled</meetingType><startTime>12/11/2026 09:00:00</startTime><endTime>12/11/2026 09:30:00</endTime><iCalUid>04000000FIXTURE</iCalUid></meetingDetails></meetingDetails>";
    let started = format!("<partlist alt=\"\"></partlist>{meeting}<callEventType>callStarted</callEventType><conversationStartTime>12/11/2026 08:59:23</conversationStartTime><conversationUrl>https://fixture.invalid/call</conversationUrl><callId>fixture-call-id</callId>");
    let ended = format!("<ended/><partlist count=\"2\"><part identity=\"8:orgid:fixture-1\"><name>8:orgid:fixture-1</name><displayName>Sam Sample</displayName><duration>8972</duration></part><part identity=\"8:orgid:fixture-2\"><name>8:orgid:fixture-2</name><displayName>Alex Example</displayName><duration>8972</duration></part></partlist>{meeting}<callEventType>callEnded</callEventType><conversationStartTime>12/11/2026 08:59:23</conversationStartTime><conversationUrl>https://fixture.invalid/call</conversationUrl><callId>fixture-call-id</callId><wasGcpBotInvited>False</wasGcpBotInvited>");
    s.messages.insert(
        chat_id.clone(),
        vec![
            Message {
                id: "fixture-call-started".to_string(),
                chat_id: chat_id.clone(),
                html: started,
                arrival: "2026-12-11T09:00:00".to_string(),
                ..Default::default()
            },
            Message {
                id: "fixture-call-ended".to_string(),
                chat_id: chat_id.clone(),
                html: ended,
                arrival: "2026-12-11T09:05:00".to_string(),
                ..Default::default()
            },
        ],
    );
}

fn fixture_emoji(s: &mut State) {
    fixture_persona(s);
    let chat_id = "fixture-emoji".to_string();
    s.chats = vec![Chat {
        id: chat_id.clone(),
        title: "Verify Team Chat".to_string(),
        members: vec![
            domain::Person { id: "fixture-oid".to_string(), name: "Alex Example".to_string() },
            domain::Person { id: "sam".to_string(), name: "Sam Sample".to_string() },
        ],
        ..Default::default()
    }];
    s.folders.clear();
    s.selected = Some(chat_id.clone());
    let grin = "<img itemscope=\"\" itemtype=\"http://schema.skype.com/Emoji\" itemid=\"grinningfacewithsmilingeyes\" src=\"https://statics.teams.cdn.office.net/evergreen-assets/personal-expressions/v2/assets/emoticons/grinningfacewithsmilingeyes/default/20_f.png\" alt=\"😄\" style=\"width:20px; height:20px\">";
    let tears = "<img itemscope=\"\" itemtype=\"http://schema.skype.com/Emoji\" itemid=\"faceholdingbacktears\" src=\"https://statics.teams.cdn.office.net/evergreen-assets/personal-expressions/v2/assets/emoticons/faceholdingbacktears/default/20_f.png\" alt=\"🥹\" style=\"width:20px; height:20px\">";
    let moai = "<img itemscope=\"\" itemtype=\"http://schema.skype.com/Emoji\" itemid=\"1f5ff_moyai\" src=\"https://statics.teams.cdn.office.net/evergreen-assets/personal-expressions/v2/assets/emoticons/1f5ff_moyai/default/20_f.png\" style=\"width:20px; height:20px\">";
    for (key, top, bottom) in [
        ("grinningfacewithsmilingeyes", [220, 80, 80], [160, 40, 40]),
        ("faceholdingbacktears", [80, 140, 220], [40, 80, 160]),
        ("1f5ff_moyai", [150, 150, 150], [90, 90, 90]),
        ("laugh", [240, 200, 60], [200, 150, 30]),
        ("heart", [220, 60, 120], [170, 30, 90]),
        ("rofl", [90, 200, 120], [50, 150, 80]),
    ] {
        s.images.insert(emoji::cdn_url(key), fixture_pixels(40, 40, top, bottom));
    }
    s.messages.insert(
        chat_id.clone(),
        vec![
            Message {
                id: "fixture-emoji-1".to_string(),
                chat_id: chat_id.clone(),
                sender_name: "Sam Sample".to_string(),
                sender_id: "sam".to_string(),
                html: format!("<p>Great work {grin} everyone {moai}</p>"),
                arrival: "2026-12-11T09:00:00".to_string(),
                reactions: vec![
                    domain::Reaction { key: "laugh".to_string(), count: 2 },
                    domain::Reaction { key: "1f5ff_moyai".to_string(), count: 1 },
                    domain::Reaction { key: "grinningfacewithsmilingeyes".to_string(), count: 3 },
                    domain::Reaction { key: "heart".to_string(), count: 1 },
                ],
                ..Default::default()
            },
            Message {
                id: "fixture-emoji-2".to_string(),
                chat_id: chat_id.clone(),
                sender_name: "Alex Example".to_string(),
                sender_id: "fixture-oid".to_string(),
                html: format!("<p>Agreed {tears}</p>"),
                arrival: "2026-12-11T09:01:00".to_string(),
                reactions: vec![domain::Reaction { key: "rofl".to_string(), count: 1 }],
                ..Default::default()
            },
        ],
    );
}

fn fixture_avatars(s: &mut State) {
    fixture_persona(s);
    let sam = "3f2a1c90-9b11-4d2e-a7c4-0f8e6b1d2a33";
    let jo = "7a1b2c3d-4e5f-4a5b-8c9d-0e1f2a3b4c5d";
    let sam_person = domain::Person {
        id: format!("8:orgid:{sam}"),
        name: "Sam Sample".to_string(),
    };
    let jo_person = domain::Person {
        id: format!("8:orgid:{jo}"),
        name: "Jo Sample".to_string(),
    };
    let self_person = domain::Person {
        id: "fixture-oid".to_string(),
        name: "Alex Example".to_string(),
    };
    let dm = Chat {
        id: "fixture-avatar-dm".to_string(),
        title: "Sam Sample".to_string(),
        preview: "Quarterly plan is ready".to_string(),
        members: vec![self_person.clone(), sam_person.clone()],
        ..Default::default()
    };
    let group = Chat {
        id: "fixture-avatar-group".to_string(),
        title: "Jo Sample, Sam Sample".to_string(),
        preview: "Draft budget attached".to_string(),
        members: vec![self_person, sam_person.clone(), jo_person],
        ..Default::default()
    };
    if let Some(key) = chat_avatar_key(&dm, &s.own_id, &s.own_name) {
        s.images.insert(key, fixture_pixels(48, 48, [61, 90, 115], [22, 34, 46]));
    }
    if let Some(key) = chat_avatar_key(&group, &s.own_id, &s.own_name) {
        s.images.insert(key, fixture_pixels(48, 48, [107, 74, 58], [76, 51, 40]));
    }
    if let Some(key) = person_photo_key(&sam_person.id) {
        s.images.insert(key, fixture_pixels(48, 48, [70, 95, 80], [30, 45, 38]));
    }
    s.chats = vec![dm, group];
    s.folders.clear();
    s.selected = Some("fixture-avatar-group".to_string());
    s.messages.insert(
        "fixture-avatar-group".to_string(),
        vec![Message {
            id: "fixture-avatar-msg".to_string(),
            chat_id: "fixture-avatar-group".to_string(),
            sender_name: "Sam Sample".to_string(),
            sender_id: sam_person.id.clone(),
            html: "<p>Quarterly plan is ready</p>".to_string(),
            arrival: "2026-12-11T09:00:00".to_string(),
            ..Default::default()
        }],
    );
    s.image_failed.clear();
    s.image_pending.clear();
    s.image_queue.clear();
}

static SCENES: &[(&str, fn(&mut State))] = &[
    ("signed-out", |_| {}),
    ("populated", fixture_persona),
    ("images", |s| fixture_images(s, false)),
    ("image-preview", |s| fixture_images(s, true)),
    ("call", fixture_call),
    ("emoji", fixture_emoji),
    ("avatars", fixture_avatars),
    ("composer", |s| {
        fixture_persona(s);
        s.emoji_open = true;
        for (at, (key, _)) in emoji::PICKER.iter().enumerate() {
            let shade = (at * 37 % 200 + 30) as u8;
            s.images.insert(emoji::cdn_url(key), fixture_pixels(40, 40, [shade, 160, 220], [shade / 2, 100, 150]));
        }
        s.session = Some(Session {
            account_id: "fixture-oid".to_string(),
            display_name: "Alex Example".to_string(),
            csa_base: "https://teams.cloud.microsoft/api/csa/fixture".to_string(),
            csa_token: "fixture".to_string(),
            ..Session::default()
        });
    }),
    ("collapsed", |s| {
        fixture_persona(s);
        s.sidebar.set_open(false);
    }),
    ("no-panel", |s| {
        fixture_persona(s);
        s.inspector.set_open(false);
    }),
    ("palette", |s| {
        fixture_persona(s);
        open_palette(s);
    }),
    ("view-options", |s| {
        fixture_persona(s);
        s.view_menu_open = true;
    }),
    ("settings", |s| s.screen = Screen::Settings),
    ("signin", |s| {
        s.screen = Screen::SignIn;
        s.status = SIGNIN_WAITING.to_string();
    }),
    ("signin-timeout", |s| {
        s.screen = Screen::SignIn;
        s.signin_timed_out = true;
        s.status = "Sign-in timed out. Retry to load the Microsoft sign-in page again.".to_string();
    }),
    ("signin-done", |s| {
        s.screen = Screen::SignIn;
        s.signed_in = true;
        s.account_label = "Alex Example".to_string();
        s.session = Some(Session {
            account_id: "fixture-oid".to_string(),
            display_name: "Alex Example".to_string(),
            csa_base: "https://teams.cloud.microsoft/api/csa/fixture".to_string(),
            csa_token: "fixture".to_string(),
            ..Session::default()
        });
        s.status = "Signed in as Alex Example. Loading your chats…".to_string();
    }),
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
fn fmt_epoch(raw: &str) -> String {
    let Ok(secs) = raw.trim().parse::<f64>() else { return raw.to_string() };
    if !secs.is_finite() || secs <= 0.0 {
        return raw.to_string();
    }
    let total = secs as i64;
    let days = total.div_euclid(86_400);
    let rem = total.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
}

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

fn photo_avatar_el(px: &Pixels, size: f32) -> El {
    el()
        .size(size, size)
        .radius(if size <= 16.0 { 4.0 } else { size / 2.0 })
        .label("Profile photo")
        .pixels_fit(px, SurfaceFit::Fill)
}

fn person_photo_key(person_id: &str) -> Option<String> {
    client::oid_of(person_id).map(|oid| format!("photo:{oid}"))
}

fn is_self_person(own_id: &str, own_name: &str, person: &Person) -> bool {
    (!own_id.is_empty()
        && (person.id == own_id
            || person.id.ends_with(own_id)
            || client::oid_of(&person.id).as_deref() == client::oid_of(own_id).as_deref()
                && client::oid_of(own_id).is_some()))
        || (!own_name.is_empty() && person.name == own_name)
}

fn chat_avatar_key(chat: &Chat, own_id: &str, own_name: &str) -> Option<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut others: Vec<(String, String)> = Vec::new();
    for person in &chat.members {
        if is_self_person(own_id, own_name, person) {
            continue;
        }
        let Some(oid) = client::oid_of(&person.id) else {
            continue;
        };
        if !seen.insert(oid.clone()) {
            continue;
        }
        others.push((oid, person.name.clone()));
    }
    if chat.members.len() >= 3 && others.len() >= 2 {
        let named: Vec<(String, String)> = others
            .iter()
            .filter(|(_, name)| !name.is_empty())
            .cloned()
            .collect();
        if named.len() >= 2 {
            return Some(format!("groupphoto:{}", client::merged_users_json(&named)));
        }
    }
    others
        .into_iter()
        .next()
        .map(|(oid, _)| format!("photo:{oid}"))
}

fn person_avatar_el(person_id: &str, name: &str, size: f32, k: &Kit, images: &HashMap<String, Pixels>) -> El {
    match person_photo_key(person_id).and_then(|key| images.get(&key)) {
        Some(px) => photo_avatar_el(px, size),
        None => avatar_el(name, size, k),
    }
}

fn chat_avatar_el(chat: &Chat, own_id: &str, own_name: &str, size: f32, k: &Kit, images: &HashMap<String, Pixels>) -> El {
    match chat_avatar_key(chat, own_id, own_name).and_then(|key| images.get(&key)) {
        Some(px) => photo_avatar_el(px, size),
        None => avatar_el(&chat.title, size, k),
    }
}

fn is_own(s: &State, message: &Message) -> bool {
    (!s.own_id.is_empty() && (message.sender_id == s.own_id || message.sender_id.ends_with(&s.own_id)))
        || (!s.own_name.is_empty() && message.sender_name == s.own_name)
}

fn current_prefs(s: &State) -> cache::PanePrefs {
    let mut pinned_chats: Vec<String> = s.pinned_chats.iter().cloned().collect();
    pinned_chats.sort();
    let mut collapsed_sections: Vec<String> = s.collapsed_sections.iter().cloned().collect();
    collapsed_sections.sort();
    cache::PanePrefs {
        sidebar_width: s.sidebar.width(),
        sidebar_open: s.sidebar.is_open(),
        inspector_width: s.inspector.width(),
        inspector_open: s.inspector.is_open(),
        pinned_chats,
        collapsed_sections,
        chat_order: s.chat_order.clone(),
        notifications_enabled: s.notifications_enabled,
        inspector_tabs: Some(s.inspector_tabs.iter().map(|t| t.id().to_string()).collect()),
        inspector_tab: s.tab.id().to_string(),
        view_sort: match s.view_sort {
            ViewSort::Updated => "updated".to_string(),
            ViewSort::Attention => "attention".to_string(),
            ViewSort::Manual => String::new(),
        },
        view_grouping: match s.view_grouping {
            ViewGrouping::Status => "status".to_string(),
            ViewGrouping::Flat => "flat".to_string(),
            ViewGrouping::Sections => String::new(),
        },
        hide_muted: s.hide_muted,
        hidden_chats: {
            let mut v: Vec<(String, String)> = s.hidden_until_reply.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            v.sort();
            v
        },
        archived_chats: {
            let mut v: Vec<String> = s.archived_chats.iter().cloned().collect();
            v.sort();
            v
        },
        manual_unread: {
            let mut v: Vec<String> = s.manual_unread.iter().cloned().collect();
            v.sort();
            v
        },
    }
}

fn effective_unread(s: &State, chat: &Chat) -> bool {
    chat.unread || s.manual_unread.contains(&chat.id)
}

fn chat_mentions(s: &State, chat: &Chat) -> bool {
    s.messages.get(&chat.id).map(|ms| ms.iter().any(|m| m.mentions_me)) == Some(true)
}

fn chat_is_hidden(s: &State, chat: &Chat) -> bool {
    s.hidden_until_reply.get(&chat.id).map(|ts| ts == &chat.ts) == Some(true)
}

fn mark_read_message(chat: &Chat, messages: &HashMap<String, Vec<Message>>) -> Message {
    messages
        .get(&chat.id)
        .and_then(|ms| ms.iter().max_by_key(|m| client::arrival_ms(&m.arrival).unwrap_or(0)).cloned())
        .unwrap_or(Message {
            chat_id: chat.id.clone(),
            arrival: chat.ts.clone(),
            client_message_id: (!chat.last_id.is_empty() && chat.last_id.bytes().all(|b| b.is_ascii_digit())).then(|| chat.last_id.clone()),
            ..Default::default()
        })
}

fn queue_mark_read(s: &mut State, chat_id: &str) {
    let Some(chat) = s.chats.iter().find(|c| c.id == chat_id).cloned() else { return };
    if !effective_unread(s, &chat) {
        return;
    }
    s.manual_unread.remove(chat_id);
    if let Some(c) = s.chats.iter_mut().find(|c| c.id == chat_id) {
        c.unread = false;
        c.unread_count = 0;
    }
    let message = mark_read_message(&chat, &s.messages);
    if s.write_inflight || !s.mark_read_queue.is_empty() {
        s.mark_read_queue.push_back((chat_id.to_string(), message));
    } else {
        spawn_write(s, WriteAction::MarkRead { chat_id: chat_id.to_string(), message });
    }
}

fn queue_mark_all_read(s: &mut State) {
    let ids: Vec<String> = s.chats.iter().filter(|c| effective_unread(s, c)).map(|c| c.id.clone()).collect();
    for id in &ids {
        queue_mark_read(s, id);
    }
    if !ids.is_empty() {
        s.status = format!("Marking {} chats as read.", ids.len());
    }
}

fn drain_mark_read_queue(s: &mut State) {
    if s.write_inflight {
        return;
    }
    if let Some((chat_id, message)) = s.mark_read_queue.pop_front() {
        spawn_write(s, WriteAction::MarkRead { chat_id, message });
    }
}

fn reset_view_filters(s: &mut State) {
    s.unread_only = false;
    s.quick_mentions = false;
    s.quick_saved = false;
    s.hide_muted = false;
    s.search_edit = TextEdit::new("");
}

fn hide_chat_until_reply(s: &mut State, id: &str) {
    if let Some(chat) = s.chats.iter().find(|c| c.id == id).cloned() {
        s.hidden_until_reply.insert(id.to_string(), chat.ts.clone());
        s.restore_stack.push(id.to_string());
        s.chat_menu = None;
        if s.selected.as_deref() == Some(id) {
            move_selection(s, 1);
        }
    }
}

fn set_archived(s: &mut State, id: &str, archived: bool) {
    if archived {
        s.archived_chats.insert(id.to_string());
        s.restore_stack.push(id.to_string());
    } else {
        s.archived_chats.remove(id);
    }
    s.chat_menu = None;
    if archived && s.selected.as_deref() == Some(id) {
        move_selection(s, 1);
    }
}

fn restore_last_closed(s: &mut State) {
    while let Some(id) = s.restore_stack.pop() {
        if s.hidden_until_reply.remove(&id).is_some() || s.archived_chats.remove(&id) {
            select_chat(s, &id);
            return;
        }
    }
}

fn chat_matches(chat: &Chat, query: &str, unread_only: bool, mentions_only: bool, saved_only: bool, messages: &HashMap<String, Vec<Message>>, manual_unread: &HashSet<String>) -> bool {
    if unread_only && !chat.unread && !manual_unread.contains(&chat.id) {
        return false;
    }
    if mentions_only
        && messages.get(&chat.id).map(|ms| ms.iter().any(|m| m.mentions_me)) != Some(true)
    {
        return false;
    }
    if saved_only
        && messages.get(&chat.id).map(|ms| ms.iter().any(|m| m.pinned)) != Some(true)
    {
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

fn collapsible_section_header(key: &str, name: &str, collapsed: bool, mark: Option<String>, t: &tok::Theme) -> El {
    let toggle_key = key.to_string();
    row()
        .key(format!("section-head-{key}"))
        .h(28.0)
        .w_full()
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(6.0)
        .hover(t.hover)
        .press(t.press)
        .role("button")
        .label(name.to_string())
        .on_press(move |st: &mut State| {
            if !st.collapsed_sections.remove(&toggle_key) {
                st.collapsed_sections.insert(toggle_key.clone());
            }
        })
        .child(
            icon(
                if collapsed {
                    &ic::CHEVRON_RIGHT
                } else {
                    &ic::CHEVRON_DOWN
                },
                12.0,
            )
            .color(t.text_secondary),
        )
        .child(text(name.to_string()).font(type_::SECTION).color(t.text_secondary).truncate())
        .children(mark.map(|m| {
            el()
                .key(format!("section-mark-{key}"))
                .grow(1.0)
                .child(text(m).font(type_::SECTION).color(t.text_secondary).truncate())
        }))
}

#[derive(Clone)]
enum Chunk {
    Md(String),
    Image(String),
}

#[derive(Clone)]
struct ParsedMessage {
    html: String,
    chunks: Vec<Chunk>,
    emojis: Vec<(String, String)>,
}

fn parse_message(message: &Message) -> ParsedMessage {
    ParsedMessage {
        html: message.html.clone(),
        chunks: body_chunks(message),
        emojis: html::inline_emojis(&message.html),
    }
}

fn parsed_message(state: &State, message: &Message) -> ParsedMessage {
    match state.parsed.get(&message.id) {
        Some(hit) if hit.html == message.html => hit.clone(),
        _ => parse_message(message),
    }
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
                let numbered = t
                    .split_once(". ")
                    .is_some_and(|(head, _)| !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()));
                if !numbered {
                    md.push_str("- ");
                }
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

fn emoji_pixels(emojis: &[(String, String)], images: &HashMap<String, Pixels>) -> HashMap<String, Pixels> {
    emojis
        .iter()
        .filter_map(|(name, url)| images.get(url).map(|px| (name.clone(), px.clone())))
        .collect()
}

fn upstream_md_style(k: &Kit, bubble: bool, width: f32) -> MarkdownStyle {
    let style = MarkdownStyle::from_kit(k)
        .muted(k.c.text_muted)
        .link(k.c.text_accent)
        .link_underline(Color::TRANSPARENT)
        .link_hover(k.c.text_accent)
        .inline_code_font(1.0, 530.0)
        .inline_code_pad(4.0)
        .code_block_font(CODE_FONT)
        .quote(k.c.border_base, 0.5, 8.0, k.c.text_muted)
        .rule(k.c.border_muted)
        .list(32.0, 8.0)
        .list_markers_outside(true)
        .list_nested_indent(16.0, 28.0)
        .text_width(width)
        .wide_fade(0.0);
    if bubble {
        let mut style = style.body_font(BUBBLE_FONT);
        for (i, heading) in BUBBLE_HEADINGS.into_iter().enumerate() {
            style = style.heading_font((i + 1) as u8, heading);
        }
        style
    } else {
        let mut style = style.body_font(MD_FONT);
        for (i, heading) in MD_HEADINGS.into_iter().enumerate() {
            style = style.heading_font((i + 1) as u8, heading);
        }
        style
    }
}

fn markdown_el(src: String, key: String, k: &Kit, emoji_px: HashMap<String, Pixels>, bubble: bool, width: f32) -> El {
    let md = Markdown::new(src);
    let md = if emoji_px.is_empty() {
        md
    } else {
        let map = std::rc::Rc::new(emoji_px);
        md.emoji(move |name| map.get(name).cloned())
    };
    md.style(upstream_md_style(k, bubble, width))
        .selectable(true)
        .scroll_wide(true)
        .wrap_anywhere(true)
        .on_link_tx(|_s: &mut State, url: &str, tx: &mut Tx| {
            let _ = tx.open_url(url);
        })
        .build(k)
        .key(key)
        .w_full()
}

fn msg_action_button(label: &str, k: &Kit, f: impl Fn(&mut State) + 'static) -> El {
    Button::new(label.to_string())
        .control_size(ControlSize::Small)
        .build(k)
        .on_press(move |st: &mut State| f(st))
}

fn msg_actions(message: &Message, k: &Kit) -> El {
    let chat_id = message.chat_id.clone();
    let message_id = message.id.clone();
    let for_reply = message.clone();
    let mut r = row().key(format!("msg-actions-{}", message.id)).gap(4.0).center_y();
    let cid = chat_id.clone();
    let mid = message_id.clone();
    r = r.child(msg_action_button("Like", k, move |st: &mut State| {
        spawn_write(
            st,
            WriteAction::React {
                chat_id: cid.clone(),
                message_id: mid.clone(),
                key: "like".to_string(),
            },
        );
    }));
    r = r.child(msg_action_button("Reply", k, move |st: &mut State| {
        st.replying_to = Some(for_reply.clone());
        st.editing_id = None;
    }));
    r = r.child(copy_button(message, k));
    r
}

fn own_bubble_menu(message: &Message, open: bool, overlay: &mut Vec<El>, k: &Kit) -> El {
    let id = message.id.clone();
    let toggle_id = id.clone();
    let button = row()
        .key(format!("msg-menu-{id}"))
        .role("button")
        .label("Message actions")
        .size(20.0, 20.0)
        .center()
        .radius(4.0)
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .on_press(move |st: &mut State| {
            st.msg_menu = if st.msg_menu.as_deref() == Some(toggle_id.as_str()) {
                None
            } else {
                Some(toggle_id.clone())
            };
        })
        .child(icon(&ic::CHEVRON_DOWN, 16.0).color(k.c.icon_muted));
    let button = if open {
        button.fill(k.c.pressed)
    } else {
        button.hover(k.c.hover).press(k.c.pressed).hover_motion(Anim::INSTANT, Anim::INSTANT)
    };
    let for_reply = message.clone();
    let for_edit = message.clone();
    let cid = message.chat_id.clone();
    let mid = message.id.clone();
    let plain = html::plain_text(&message.html);
    let mut menu = Menu::new(format!("msg-menu-popup-{id}"))
        .label("Message actions")
        .trigger(button)
        .open(open)
        .min_width(160.0)
        .on_close(|st: &mut State| st.msg_menu = None);
    for (key, name) in QUICK_REACTIONS {
        let react_cid = cid.clone();
        let react_mid = mid.clone();
        let react_key = key.to_string();
        menu = menu.item(
            MenuItem::new(name.to_string())
                .key(format!("msg-react-{key}-{id}"))
                .on_select(move |st: &mut State| {
                    spawn_write(
                        st,
                        WriteAction::React {
                            chat_id: react_cid.clone(),
                            message_id: react_mid.clone(),
                            key: react_key.clone(),
                        },
                    );
                }),
        );
    }
    menu = menu.item(
        MenuItem::new("Reply")
            .key(format!("msg-reply-{id}"))
            .on_select(move |st: &mut State| {
                st.replying_to = Some(for_reply.clone());
                st.editing_id = None;
            }),
    );
    menu = menu.item(
        MenuItem::new("Copy message")
            .key(format!("msg-copy-{id}"))
            .on_select_tx(move |_st: &mut State, tx: &mut Tx| {
                tx.copy(plain.clone());
            }),
    );
    let edit_mid = mid.clone();
    menu = menu.item(
        MenuItem::new("Edit")
            .key(format!("msg-edit-{id}"))
            .on_select(move |st: &mut State| {
                st.editing_id = Some(edit_mid.clone());
                st.composer_edit = TextEdit::new(html::one_line(&html::plain_text(&for_edit.html)));
                st.replying_to = None;
            }),
    );
    let del_cid = cid.clone();
    let del_mid = mid.clone();
    menu = menu.item(
        MenuItem::new("Delete")
            .key(format!("msg-delete-{id}"))
            .danger(true)
            .on_select(move |st: &mut State| {
                spawn_write(
                    st,
                    WriteAction::Delete {
                        chat_id: del_cid.clone(),
                        message_id: del_mid.clone(),
                    },
                );
            }),
    );
    let trigger = menu.build(k, overlay);
    let fill = k.c.layer_02;
    let fade = el()
        .key("menu-fade")
        .w(16.0)
        .h(20.0)
        .linear_gradient(std::f32::consts::FRAC_PI_2, [(0.0, fill.alpha(0.0)), (1.0, fill)]);
    let under = el().key("menu-under").size(20.0, 20.0).fill(fill).child(trigger);
    row()
        .key(format!("msg-menu-corner-{id}"))
        .pin(None, Some(MENU_INSET), Some(MENU_INSET), None)
        .h(20.0)
        .child(fade)
        .child(under)
}

fn copy_button(message: &Message, k: &Kit) -> El {
    CopyButton::new(html::plain_text(&message.html))
        .control_size(ControlSize::Small)
        .build(k)
        .key(format!("copy-{}", message.id))
}

fn insert_emoji(s: &mut State, ch: &str) {
    let mut pos = s.composer_edit.focus.min(s.composer_edit.text.len());
    while pos > 0 && !s.composer_edit.text.is_char_boundary(pos) {
        pos -= 1;
    }
    s.composer_edit.text.insert_str(pos, ch);
    let caret = pos + ch.len();
    s.composer_edit.set_selection(caret, caret);
    s.composer_edit.focused = true;
}

fn stop_glyph_swap() -> Transition {
    Transition::scale(0.5)
        .allow_small_scale()
        .springs(SpringPair::new(Spring::new(0.2, 0.0), Spring::new(0.14, 0.0)))
}

fn submit_button_el(s: &State, dark: bool, k: &Kit) -> El {
    let live = !s.composer_edit.text.trim().is_empty() && !s.write_inflight;
    let label = if s.editing_id.is_some() { "Save" } else { "Send" };
    let a = if live { 1.0 } else { 0.4 };
    let dim = |c: Color| c.alpha(c.a * a);
    let mut base = el()
        .key("submit")
        .role("button")
        .label(label)
        .size(28.0, 28.0)
        .radius(6.0)
        .center()
        .fill(dim(k.c.bg_icon_button_contrast))
        .gradient(Color::WHITE.alpha((if dark { 0.6 } else { 0.2 }) * a), Color::TRANSPARENT)
        .motion(Spring::NONE)
        .motion_intent(MotionIntent::CUT);
    for layer in &k.elevation.button_contrast {
        base = base.box_shadow(Shadow {
            y: layer.y,
            blur: layer.blur,
            spread: layer.spread,
            color: dim(layer.color),
            inset: layer.inset,
            ..Shadow::default()
        });
    }
    let glyph = icon(&ic::ARROW_UP, 16.0)
        .key("send-glyph")
        .color(dim(k.c.submit_fg))
        .transition(stop_glyph_swap());
    if live {
        base.hover(k.c.contrast_hover)
            .press(k.c.contrast_pressed)
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .help(label)
            .help_above()
            .on_press(|st: &mut State, _tx: &mut Tx| submit_composer(st))
            .child(glyph)
    } else {
        base.disabled(true).focusable(false).hit().cursor(Cursor::NotAllowed).child(glyph)
    }
}

const BENTO_BASE: f32 = 360.0;
const BENTO_MAX_ROW: f32 = 420.0;
const BENTO_GAP: f32 = 4.0;
const BENTO_RADIUS: f32 = 10.0;

fn bento_rows(n: usize) -> Vec<(usize, usize)> {
    let pairs = match n % 3 { _ if n <= 2 => 1, 0 => 0, 1 => 2, _ => 1 };
    let mut out = Vec::new();
    let mut at = 0;
    for _ in 0..pairs.min(n / 2) {
        out.push((at, 2));
        at += 2;
    }
    while at < n {
        let take = (n - at).min(3);
        out.push((at, take));
        at += take;
    }
    out
}

struct BentoBlock {
    width: f32,
}

impl BentoBlock {
    fn h(&self, at_base: f32) -> f32 {
        (at_base * self.width / BENTO_BASE).min(BENTO_MAX_ROW)
    }

    fn justified(&self, aspects: &[f32], y: f32, out: &mut Vec<[f32; 4]>) -> f32 {
        let room = self.width - BENTO_GAP * (aspects.len() - 1) as f32;
        let sum: f32 = aspects.iter().sum();
        let ceiling = self.h(if aspects.len() == 2 { 240.0 } else { 170.0 });
        let h = (room / sum).clamp(self.h(96.0), ceiling).round();
        let mut x = 0.0;
        for (i, a) in aspects.iter().enumerate() {
            let w = if i + 1 == aspects.len() { self.width - x } else { (room * a / sum).round() };
            out.push([x, y, w, h]);
            x += w + BENTO_GAP;
        }
        h
    }

    fn hero(&self, a: &[f32]) -> ((f32, f32), Vec<[f32; 4]>) {
        let width = self.width;
        if a[0] < 1.0 {
            let h = self.h(280.0).round();
            let big = (h * a[0]).clamp(width * 0.5, width * 0.62).round();
            let (x, w, half) = (big + BENTO_GAP, width - big - BENTO_GAP, ((h - BENTO_GAP) / 2.0).round());
            ((width, h), vec![[0.0, 0.0, big, h], [x, 0.0, w, half], [x, half + BENTO_GAP, w, h - half - BENTO_GAP]])
        } else {
            let top = (width / a[0]).clamp(self.h(150.0), self.h(220.0)).round();
            let mut tiles = vec![[0.0, 0.0, width, top]];
            let below = self.justified(&a[1..], top + BENTO_GAP, &mut tiles);
            ((width, top + BENTO_GAP + below), tiles)
        }
    }
}

fn bento_tiles(sizes: &[(f32, f32)], width: f32) -> ((f32, f32), Vec<[f32; 4]>) {
    let aspect = |&(w, h): &(f32, f32)| (w / h.max(1.0)).clamp(0.4, 2.5);
    let aspects: Vec<f32> = sizes.iter().map(aspect).collect();
    let b = BentoBlock { width: width.max(BENTO_BASE) };
    match sizes {
        [] => ((0.0, 0.0), Vec::new()),
        [(w, h)] => ((*w, *h), vec![[0.0, 0.0, *w, *h]]),
        [_, _, _] => b.hero(&aspects),
        _ => {
            let mut tiles = Vec::new();
            let mut y = 0.0;
            for (start, n) in bento_rows(aspects.len()) {
                let h = b.justified(&aspects[start..start + n], y, &mut tiles);
                y += h + BENTO_GAP;
            }
            ((b.width, y - BENTO_GAP), tiles)
        }
    }
}

fn thumb_size(px: &Pixels) -> (f32, f32) {
    let (w, h) = px.size();
    let (w, h) = (w as f32 / 2.0, h as f32 / 2.0);
    let k = (320.0 / w.max(1.0)).min(240.0 / h.max(1.0)).min(1.0);
    ((w * k).max(24.0), (h * k).max(24.0))
}

fn image_flight() -> Spring {
    Spring::new(0.2, 0.0)
}

fn tile_ring(name: &str, color: Color) -> El {
    el()
        .key(name.to_string())
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(BENTO_RADIUS)
        .box_shadow(Shadow { spread: 0.5, color, inset: true, ..Shadow::default() })
        .inert()
        .a11y_hidden()
}

fn tile_bordered(tile: El, interactive: bool, k: &Kit) -> El {
    if interactive {
        tile.hover_group()
            .hover_motion(Anim::INSTANT, Anim::INSTANT)
            .child(tile_ring("border", k.c.border_muted).group_opacity(1.0, 0.0))
            .child(tile_ring("hover-border", k.c.border_strong).group_opacity(0.0, 1.0))
    } else {
        tile.child(tile_ring("border", k.c.border_muted))
    }
}

fn image_place_id(message_id: &str, chunk_index: usize) -> String {
    format!("img-{message_id}-{chunk_index}")
}

fn chat_image_strip(state: &State, messages: &[Message]) -> Vec<(String, String)> {
    let mut strip = Vec::new();
    for m in messages {
        for (i, chunk) in parsed_message(state, m).chunks.iter().enumerate() {
            if let Chunk::Image(url) = chunk {
                strip.push((image_place_id(&m.id, i), url.clone()));
            }
        }
    }
    strip
}

fn shared_image_strip(state: &State, messages: &[Message]) -> Vec<(String, String)> {
    let mut strip: Vec<(String, String)> = Vec::new();
    for m in messages {
        for chunk in parsed_message(state, m).chunks {
            if let Chunk::Image(url) = chunk {
                if !strip.iter().any(|(_, u)| u == &url) {
                    strip.push((format!("shared-media:{url}"), url.clone()));
                }
            }
        }
    }
    strip
}

fn open_image_viewing(s: &mut State, tx: &mut Tx, strip: Vec<(String, String)>, at: usize) {
    s.zoom.reset();
    s.viewing = Some(ImageViewing { strip, at });
    tx.animated();
    tx.focus(rune_kit::image_zoom::CLOSE_KEY, false);
}

fn close_image_viewing(s: &mut State, tx: &mut Tx) {
    s.viewing = None;
    tx.animated();
}

fn step_image_viewing(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let m = ev.mods;
    if m.cmd || m.ctrl || m.alt || m.logo || m.shift || !matches!(ev.key, Key::Left | Key::Right) {
        return false;
    }
    if s.zoom.owns_escape() {
        return true;
    }
    let Some(viewing) = &s.viewing else { return true };
    let loaded = |j: usize| viewing.strip.get(j).is_some_and(|(_, url)| s.images.contains_key(url));
    let next = if ev.key == Key::Left {
        (0..viewing.at).rev().find(|&j| loaded(j))
    } else {
        (viewing.at + 1..viewing.strip.len()).find(|&j| loaded(j))
    };
    if let Some(j) = next {
        tx.instant();
        s.zoom.reset();
        if let Some(v) = &mut s.viewing {
            v.at = j;
        }
    }
    true
}

fn image_gallery(message: &Message, run: &[(usize, String)], images: &HashMap<String, Pixels>, failed: &HashSet<String>, viewing_id: Option<&str>, strip: &[(String, String)], gallery_width: f32, t: &tok::Theme, k: &Kit) -> El {
    let sizes: Vec<(f32, f32)> = run
        .iter()
        .map(|(_, url)| images.get(url).map(thumb_size).unwrap_or((160.0, 120.0)))
        .collect();
    let width = if run.len() > 1 { gallery_width } else { 0.0 };
    let ((bw, bh), tiles) = bento_tiles(&sizes, width);
    let mut block = el().key(format!("images-{}-{}", message.id, run[0].0)).size(bw, bh);
    for ((chunk_idx, url), [x, y, w, h]) in run.iter().zip(tiles) {
        let place_id = image_place_id(&message.id, *chunk_idx);
        let tile_key = format!("img-{}-{chunk_idx}", message.id);
        if viewing_id == Some(place_id.as_str()) {
            block = block.child(el().key("image-viewer-held").size(w, h).absolute(x, y));
            continue;
        }
        if let Some(px) = images.get(url) {
            let at = strip.iter().position(|(id, _)| id == &place_id).unwrap_or(0);
            let strip_owned: Vec<(String, String)> = if strip.is_empty() { vec![(place_id.clone(), url.clone())] } else { strip.to_vec() };
            let thumb = el()
                .key(tile_key)
                .label("Image")
                .size(w, h)
                .radius(BENTO_RADIUS)
                .fill(t.control_track)
                .pixels_fit(px, SurfaceFit::Fill)
                .absolute(x, y)
                .matched(place_id)
                .token_motion(image_flight())
                .cursor(Cursor::ZoomIn)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    open_image_viewing(st, tx, strip_owned.clone(), at);
                });
            block = block.child(tile_bordered(thumb, true, k));
        } else if failed.contains(url) {
            let url_key = url.clone();
            let tile = el()
                .key(tile_key)
                .label("Retry image")
                .size(w, h)
                .radius(BENTO_RADIUS)
                .fill(t.control_track)
                .center()
                .absolute(x, y)
                .cursor(Cursor::Pointer)
                .role("button")
                .on_press(move |st: &mut State| {
                    st.image_failed.remove(&url_key);
                })
                .child(icon(&ic::OUTLINE_PHOTO, 20.0).color(t.text_secondary));
            block = block.child(tile_bordered(tile, true, k));
        } else {
            let tile = el()
                .key(tile_key)
                .label("Image")
                .size(w, h)
                .radius(BENTO_RADIUS)
                .fill(t.control_track)
                .absolute(x, y);
            block = block.child(tile_bordered(tile, false, k));
        }
    }
    block
}

fn image_viewer(s: &State, cx: &Cx<State>, k: &Kit) -> Vec<El> {
    let Some(viewing) = &s.viewing else { return Vec::new() };
    let Some((place_id, url)) = viewing.place() else { return Vec::new() };
    let Some(px) = s.images.get(url) else { return Vec::new() };
    let window = cx
        .layout_size(rune_kit::image_zoom::KEY)
        .or_else(|| cx.layout_size("shell-root"))
        .unwrap_or([1280.0, 820.0]);
    let fade = SpringPair::new(Spring::new(0.15, 0.0), Spring::new(0.12, 0.0));
    let scrim = el()
        .key("image-viewer-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(k.c.scrim)
        .transition(Transition::opacity().springs(fade));
    let (nw, nh) = px.size();
    let natural = [nw.max(1) as f32, nh.max(1) as f32];
    let picture = el()
        .key("image-viewer-picture")
        .w_full()
        .h_full()
        .radius(k.radius.md * s.zoom.view().scale)
        .matched(place_id.clone())
        .token_motion(image_flight())
        .pixels_fit(px, SurfaceFit::Fill)
        .transition(Transition::scale(0.96).springs(fade));
    let picture = if s.zoom.gliding() { picture } else { picture.animated_changes() };
    let image = el()
        .key("image-viewer")
        .role("img")
        .label("Image")
        .transition(Transition::none())
        .child(picture);
    let preview = Preview::new(|st: &mut State| &mut st.zoom, natural, image)
        .icons(&ic::MINUS, &ic::PLUS)
        .labels("Zoom out", "Zoom to fit", "Zoom in", "Close")
        .format_level(|n| format!("{n}%"))
        .controls_transition(Transition::opacity().springs(fade))
        .pan_cursors(false)
        .on_close(|st: &mut State, tx: &mut Tx| close_image_viewing(st, tx))
        .on_key(step_image_viewing)
        .build(&s.zoom, k, window, cx.is_reduced_motion())
        .role("dialog")
        .label("Image");
    vec![scrim, preview]
}

fn message_row(message: &Message, show_header: bool, joined_above: bool, joined_below: bool, menu_open: bool, own: bool, state: &State, overlay: &mut Vec<El>, images: &HashMap<String, Pixels>, failed: &HashSet<String>, viewing_id: Option<&str>, strip: &[(String, String)], gallery_width: f32, t: &tok::Theme, k: &Kit) -> El {
    let name = if message.sender_name.is_empty() {
        "Unknown".to_string()
    } else {
        message.sender_name.clone()
    };
    let time = fmt_ts(&message.arrival);
    let mut chunks: Vec<El> = Vec::new();
    let parsed = parsed_message(state, message);
    let src_chunks = &parsed.chunks;
    let effective_width = if own { gallery_width.min(BUBBLE_MAX - 24.0) } else { gallery_width };
    let mut i = 0;
    while i < src_chunks.len() {
        match &src_chunks[i] {
            Chunk::Md(src) => {
                chunks.push(markdown_el(src.clone(), format!("md-{}-{i}", message.id), k, emoji_pixels(&parsed.emojis, images), own, effective_width));
                i += 1;
            }
            Chunk::Image(_) => {
                let mut run: Vec<(usize, String)> = Vec::new();
                while i < src_chunks.len() {
                    if let Chunk::Image(url) = &src_chunks[i] {
                        run.push((i, url.clone()));
                        i += 1;
                    } else {
                        break;
                    }
                }
                chunks.push(image_gallery(message, &run, images, failed, viewing_id, strip, effective_width, t, k));
            }
        }
    }
    let reactions = if message.reactions.is_empty() {
        None
    } else {
        Some(row().gap(6.0).children(message.reactions.iter().map(|r| {
            let mut chip = el()
                .key(format!("rx-{}-{}", message.id, r.key))
                .radius(10.0)
                .fill(t.control_track)
                .px(8.0)
                .py(2.0);
            if emoji::is_pack_key(&r.key) {
                let url = emoji::cdn_url(&r.key);
                let count = text(r.count.to_string()).font(type_::BODY).color(t.text);
                let inner = if let Some(px) = images.get(&url) {
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(el().key("rx-face").size(16.0, 16.0).radius(3.0).label(r.key.clone()).pixels_fit(px, SurfaceFit::Fill))
                        .child(count)
                } else if failed.contains(&url) {
                    row().gap(4.0).center_y().child(text(r.key.clone()).font(type_::BODY).color(t.text)).child(count)
                } else {
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(el().key("rx-face").size(16.0, 16.0).radius(3.0).fill(t.text_secondary.alpha(0.3)))
                        .child(count)
                };
                chip = chip.child(inner);
            } else {
                chip = chip.child(text(format!("{} {}", r.key, r.count)).font(type_::BODY).color(t.text));
            }
            chip
        })))
    };
    let root = if own {
        let top = if joined_above { 4.0 } else { 10.0 };
        let end = if joined_below { 4.0 } else { 10.0 };
        let mut bubble = col()
            .key(format!("msg-{}", message.id))
            .gap(6.0)
            .max_w(BUBBLE_MAX)
            .shrink()
            .px(12.0)
            .py(8.0)
            .corners([10.0, top, end, 10.0])
            .fill(k.c.layer_02)
            .hover_group_focus()
            .hover_motion(Anim::INSTANT, Anim::INSTANT);
        bubble = bubble.children(chunks);
        if let Some(r) = reactions {
            bubble = bubble.child(r);
        }
        let corner = own_bubble_menu(message, menu_open, overlay, k);
        let corner = if menu_open { corner } else { corner.group_opacity(0.0, 1.0) };
        bubble = bubble.child(corner);
        let face = row().w_full().justify_end().child(row().w_frac(0.82).justify_end().child(bubble));
        let mut stack = col().key(format!("row-{}", message.id)).w_full().child(face);
        if !joined_below {
            stack = stack.child(
                row()
                    .key(format!("msg-meta-{}", message.id))
                    .w_full()
                    .h(20.0)
                    .mt(8.0)
                    .justify_end()
                    .child(text(time).font(PROMPT_META).color(k.c.text_faint)),
            );
        }
        stack
    } else {
        let mut body = col().key(format!("msg-{}", message.id)).w_full().gap(6.0).hover_group();
        if show_header {
            let mut head = row().gap(8.0).center_y().child(person_avatar_el(&message.sender_id, &name, 24.0, k, images))
                .child(text(name.clone()).font(type_::BODY).color(t.text))
                .child(text(time).font(type_::BODY).color(t.text_secondary).truncate());
            head = head.child(msg_actions(message, k).group_opacity(0.0, 1.0));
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
    root
}

fn filter_pill(label: &str, active: bool, t: &tok::Theme, f: impl Fn(&mut State) + 'static) -> El {
    el()
        .key(format!("pill-{label}"))
        .radius(10.0)
        .px(8.0)
        .py(2.0)
        .fill(if active { t.text } else { t.control_track })
        .child(text(label.to_string()).font(type_::BODY).color(if active { t.bg } else { t.text }))
        .on_press(move |st: &mut State| f(st))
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

fn sidebar_sections(s: &State) -> Vec<(String, String, Vec<String>)> {
    let query = s.search_edit.text.clone();
    let in_folders: HashSet<&str> = s
        .folders
        .iter()
        .flat_map(|f| f.chat_ids.iter().map(|id| id.as_str()))
        .collect();
    let known_teams: HashSet<&str> = s.teams.iter().map(|t| t.name.as_str()).collect();
    let matches = |c: &Chat| {
        !chat_is_hidden(s, c)
            && !(s.hide_muted && c.muted)
            && chat_matches(c, &query, s.unread_only, s.quick_mentions, s.quick_saved, &s.messages, &s.manual_unread)
    };
    let matches_live = |c: &Chat| matches(c) && !s.archived_chats.contains(&c.id);
    let sort_ids = |ids: &mut Vec<String>| match s.view_sort {
        ViewSort::Manual => {
            let server_pos: HashMap<&str, usize> = s.chats.iter().enumerate().map(|(i, c)| (c.id.as_str(), i)).collect();
            ids.sort_by_key(|id| {
                let rank = s
                    .chat_order
                    .iter()
                    .position(|x| x == id)
                    .map(|i| i as u64)
                    .unwrap_or(1_000_000u64.saturating_add(server_pos.get(id.as_str()).copied().unwrap_or(usize::MAX) as u64));
                (rank, server_pos.get(id.as_str()).copied().unwrap_or(usize::MAX))
            });
        }
        ViewSort::Updated => {
            ids.sort_by(|a, b| {
                let at = |id: &str| s.chats.iter().find(|c| c.id == id).map(|c| client::arrival_ms(&c.ts).unwrap_or(0)).unwrap_or(0);
                at(b).cmp(&at(a)).then_with(|| a.cmp(b))
            });
        }
        ViewSort::Attention => {
            ids.sort_by(|a, b| {
                let rank = |id: &str| {
                    s.chats
                        .iter()
                        .find(|c| c.id == id)
                        .map(|c| if effective_unread(s, c) || chat_mentions(s, c) { 0 } else { 1 })
                        .unwrap_or(1)
                };
                let at = |id: &str| s.chats.iter().find(|c| c.id == id).map(|c| client::arrival_ms(&c.ts).unwrap_or(0)).unwrap_or(0);
                rank(a).cmp(&rank(b)).then_with(|| at(b).cmp(&at(a))).then_with(|| a.cmp(b))
            });
        }
    };
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
    let push_archived = |out: &mut Vec<(String, String, Vec<String>)>| {
        let mut ids: Vec<String> = s
            .chats
            .iter()
            .filter(|c| s.archived_chats.contains(&c.id) && matches(c))
            .map(|c| c.id.clone())
            .collect();
        if !ids.is_empty() {
            sort_ids(&mut ids);
            out.push(("archived".to_string(), "Archived".to_string(), ids));
        }
    };
    match s.view_grouping {
        ViewGrouping::Status => {
            let mut attention: Vec<String> = s
                .chats
                .iter()
                .filter(|c| matches_live(c) && (effective_unread(s, c) || chat_mentions(s, c)))
                .map(|c| c.id.clone())
                .collect();
            let mut rest: Vec<String> = s
                .chats
                .iter()
                .filter(|c| matches_live(c) && !attention.contains(&c.id))
                .map(|c| c.id.clone())
                .collect();
            if !attention.is_empty() {
                sort_ids(&mut attention);
                out.push(("attention".to_string(), "Needs attention".to_string(), attention));
            }
            if !rest.is_empty() {
                sort_ids(&mut rest);
                out.push(("recent-bucket".to_string(), "Recent".to_string(), rest));
            }
        }
        ViewGrouping::Flat => {
            let mut ids: Vec<String> = s.chats.iter().filter(|c| matches_live(c)).map(|c| c.id.clone()).collect();
            if !ids.is_empty() {
                sort_ids(&mut ids);
                out.push(("all".to_string(), "All chats".to_string(), ids));
            }
        }
        ViewGrouping::Sections => {
            let mut pinned: Vec<String> = s
                .chats
                .iter()
                .filter(|c| s.pinned_chats.contains(&c.id) && matches_live(c))
                .map(|c| c.id.clone())
                .collect();
            if !pinned.is_empty() {
                sort_ids(&mut pinned);
                out.push(("pinned".to_string(), "Pinned".to_string(), pinned));
            }
            for folder in &s.folders {
                let mut ids: Vec<String> = folder
                    .chat_ids
                    .iter()
                    .filter(|id| {
                        s.chats
                            .iter()
                            .find(|c| &c.id == *id)
                            .map(|c| !s.pinned_chats.contains(&c.id) && matches_live(c))
                            == Some(true)
                    })
                    .cloned()
                    .collect();
                if !ids.is_empty() {
                    sort_ids(&mut ids);
                    let name = if folder.name.is_empty() {
                        "Folder".to_string()
                    } else {
                        folder.name.clone()
                    };
                    let key = if folder.id.is_empty() {
                        format!("folder:{name}")
                    } else {
                        format!("folder:{}", folder.id)
                    };
                    out.push((key, name, ids));
                }
            }
            for team in &s.teams {
                let mut ids: Vec<String> = s
                    .chats
                    .iter()
                    .filter(|c| {
                        c.team_name == team.name
                            && !in_folders.contains(c.id.as_str())
                            && !s.pinned_chats.contains(&c.id)
                            && matches_live(c)
                    })
                    .map(|c| c.id.clone())
                    .collect();
                if !ids.is_empty() {
                    sort_ids(&mut ids);
                    out.push((format!("team:{}", team.name), team.name.clone(), ids));
                }
            }
            let mut recent: Vec<String> = s
                .chats
                .iter()
                .filter(|c| {
                    !in_folders.contains(c.id.as_str())
                        && !s.pinned_chats.contains(&c.id)
                        && (c.team_name.is_empty() || !known_teams.contains(c.team_name.as_str()))
                        && matches_live(c)
                })
                .map(|c| c.id.clone())
                .collect();
            if !recent.is_empty() {
                sort_ids(&mut recent);
                out.push(("recent".to_string(), "Recent".to_string(), recent));
            }
        }
    }
    push_archived(&mut out);
    out
}
fn select_chat(s: &mut State, id: &str) {
    s.screen = Screen::Main;
    s.manual_unread.remove(id);
    s.selected = Some(id.to_string());
    s.status.clear();
    s.far_from_bottom = false;
    s.msg_menu = None;
    s.chat_menu = None;
    s.emoji_open = false;
    s.viewing = None;
    s.needs_fetch = true;
}

fn move_selection(s: &mut State, delta: i32) {
    let flat: Vec<String> = sidebar_sections(s)
        .into_iter()
        .filter(|(key, _, _)| !s.collapsed_sections.contains(key))
        .flat_map(|(_, _, ids)| ids)
        .collect();
    if flat.is_empty() {
        return;
    }
    let idx = match s
        .selected
        .as_ref()
        .and_then(|id| flat.iter().position(|x| x == id))
    {
        Some(i) => (i as i32 + delta).clamp(0, flat.len() as i32 - 1) as usize,
        None => 0,
    };
    let id = flat[idx].clone();
    if s.selected.as_deref() != Some(id.as_str()) {
        select_chat(s, &id);
    }
}

fn visible_flat(s: &State) -> Vec<String> {
    sidebar_sections(s)
        .into_iter()
        .filter(|(key, _, _)| !s.collapsed_sections.contains(key))
        .flat_map(|(_, _, ids)| ids)
        .collect()
}

fn move_selection_wrap(s: &mut State, delta: i32) {
    let flat = visible_flat(s);
    if flat.is_empty() {
        return;
    }
    let idx = match s.selected.as_ref().and_then(|id| flat.iter().position(|x| x == id)) {
        Some(i) => (i as i32 + delta).rem_euclid(flat.len() as i32) as usize,
        None => {
            if delta < 0 {
                flat.len() - 1
            } else {
                0
            }
        }
    };
    let id = flat[idx].clone();
    if s.selected.as_deref() != Some(id.as_str()) {
        select_chat(s, &id);
    }
}

fn move_selection_unseen(s: &mut State, delta: i32) {
    let flat = visible_flat(s);
    let unseen: Vec<String> = flat
        .iter()
        .filter(|id| {
            s.chats
                .iter()
                .find(|c| &c.id == *id)
                .map(|c| effective_unread(s, c) || chat_mentions(s, c))
                == Some(true)
        })
        .cloned()
        .collect();
    if unseen.is_empty() {
        return;
    }
    let idx = match s.selected.as_ref().and_then(|id| unseen.iter().position(|x| x == id)) {
        Some(i) => (i as i32 + delta).rem_euclid(unseen.len() as i32) as usize,
        None => {
            if delta < 0 {
                unseen.len() - 1
            } else {
                0
            }
        }
    };
    let id = unseen[idx].clone();
    if s.selected.as_deref() != Some(id.as_str()) {
        select_chat(s, &id);
    }
}

fn toggle_pin_chat(s: &mut State, id: &str, _tx: &mut Tx) {
    if !s.pinned_chats.remove(id) {
        s.pinned_chats.insert(id.to_string());
    }
}

fn open_inspector_tab(s: &mut State, tab: InspectorTab) {
    if !s.inspector_tabs.contains(&tab) {
        s.inspector_tabs.push(tab);
    }
    s.tab = tab;
    s.inspector_menu = None;
    s.inspector_add_open = false;
}

fn remove_inspector_tab(s: &mut State, tab: InspectorTab) {
    let Some(idx) = s.inspector_tabs.iter().position(|t| *t == tab) else { return };
    let was_active = s.tab == tab;
    s.inspector_tabs.remove(idx);
    if s.inspector_menu.map(|(t, _)| t) == Some(tab) {
        s.inspector_menu = None;
    }
    if was_active {
        s.tab = if idx > 0 {
            s.inspector_tabs[idx - 1]
        } else {
            s.inspector_tabs.first().copied().unwrap_or(InspectorTab::People)
        };
    }
    if s.inspector_tabs.is_empty() {
        s.inspector.set_open(false);
    }
}

fn close_inspector_tab(s: &mut State, id: &str, _tx: &mut Tx) {
    if let Some(tab) = InspectorTab::from_id(id) {
        remove_inspector_tab(s, tab);
    }
}

fn close_other_inspector_tabs(s: &mut State, keep: InspectorTab) {
    s.inspector_tabs.retain(|t| *t == keep);
    s.tab = keep;
    s.inspector_menu = None;
}

fn close_inspector_tabs_right(s: &mut State, keep: InspectorTab) {
    if let Some(idx) = s.inspector_tabs.iter().position(|t| *t == keep) {
        s.inspector_tabs.truncate(idx + 1);
        if !s.inspector_tabs.contains(&s.tab) {
            s.tab = keep;
        }
    }
    s.inspector_menu = None;
}

fn reorder_inspector_tab(s: &mut State, r: TabReorder, _tx: &mut Tx) {
    if r.from >= s.inspector_tabs.len() || r.to >= s.inspector_tabs.len() {
        return;
    }
    if s.inspector_tabs.get(r.from).map(|t| t.id() != r.id.as_str()) == Some(true) {
        return;
    }
    let moved = s.inspector_tabs.remove(r.from);
    s.inspector_tabs.insert(r.to, moved);
}

fn reorder_chat_tab(s: &mut State, r: TabReorder, _tx: &mut Tx) {
    let mut flat: Vec<String> = sidebar_sections(s).into_iter().flat_map(|(_, _, ids)| ids).collect();
    if r.from >= flat.len() || r.to >= flat.len() || flat.get(r.from).map(|x| x != &r.id) == Some(true) {
        return;
    }
    let moved = flat.remove(r.from);
    flat.insert(r.to, moved);
    let rest: Vec<String> = s.chat_order.iter().filter(|id| !flat.contains(id)).cloned().collect();
    s.chat_order = flat.into_iter().chain(rest).collect();
}

thread_local! {
    static TORN_CHAT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn init_torn() -> State {
    let mut st = init();
    if let Some(id) = TORN_CHAT.with(|c| c.borrow_mut().take()) {
        st.selected = Some(id);
        st.sidebar.set_open(false);
        st.secondary = true;
        st.needs_fetch = true;
    }
    st
}

fn tear_out_chat(s: &mut State, t: TabTearOut, _tx: &mut Tx) {
    let Some(chat) = s.chats.iter().find(|c| c.id == t.id).cloned() else { return };
    TORN_CHAT.with(|c| *c.borrow_mut() = Some(chat.id.clone()));
    let spec = WindowSpec::new(
        format!("chat-{}", chat.id),
        AppSpec {
            fonts: rune_theme_opencode::FONTS,
            families: rune_theme_opencode::FAMILIES,
            on_key: Some(on_key),
            scenes: SCENES,
            poll: Some(poll),
            ..AppSpec::new("OpenTeams", (900.0, 700.0), init_torn, view)
        },
    );
    let chrome = Chrome { full_size_content: true, traffic_lights: Some((16.0, 25.0)), drag_regions: true };
    let _ = rune::open_window(spec.chrome(chrome));
}

fn palette_commands(s: &State) -> Vec<(&'static str, String)> {
    vec![
        ("sidebar", "Toggle sidebar".to_string()),
        ("inspector", "Toggle inspector".to_string()),
        ("settings", "Settings".to_string()),
        ("mark-all-read", "Mark all as read".to_string()),
        ("reset-filters", "Reset filters".to_string()),
        ("next-unread", "Go to next unread chat".to_string()),
        (
            "sign-in",
            if s.signed_in { "Disconnect".to_string() } else { "Sign in".to_string() },
        ),
    ]
}

fn palette_items(s: &State) -> Vec<PaletteEntry> {
    let q = s.palette_edit.text.trim().to_lowercase();
    let mut out: Vec<PaletteEntry> = Vec::new();
    let chat_hit = |c: &Chat| {
        q.is_empty()
            || c.title.to_lowercase().contains(&q)
            || c.preview.to_lowercase().contains(&q)
            || c.members.iter().any(|m| m.name.to_lowercase().contains(&q))
    };
    for c in s.chats.iter().filter(|c| chat_hit(c)).take(6) {
        out.push(PaletteEntry::Chat(c.id.clone()));
    }
    if !q.is_empty() {
        let mut seen: Vec<String> = Vec::new();
        for c in &s.chats {
            for m in &c.members {
                if m.name.to_lowercase().contains(&q) && !seen.contains(&m.id) {
                    seen.push(m.id.clone());
                    out.push(PaletteEntry::Chat(c.id.clone()));
                }
            }
            if seen.len() >= 3 {
                break;
            }
        }
    }
    for (id, label) in palette_commands(s) {
        if q.is_empty() || label.to_lowercase().contains(&q) {
            out.push(PaletteEntry::Command(id, label));
        }
    }
    out
}

fn palette_entry_label(s: &State, entry: &PaletteEntry) -> String {
    match entry {
        PaletteEntry::Chat(id) => s
            .chats
            .iter()
            .find(|c| &c.id == id)
            .map(|c| {
                if c.members.len() == 2 {
                    c.members.iter().find(|m| m.id != s.own_id).map(|m| m.name.clone()).unwrap_or_else(|| c.title.clone())
                } else {
                    c.title.clone()
                }
            })
            .unwrap_or_else(|| id.clone()),
        PaletteEntry::Command(_, label) => label.clone(),
    }
}

fn activate_palette_entry(s: &mut State, entry: PaletteEntry) {
    s.palette_open = false;
    match entry {
        PaletteEntry::Chat(id) => select_chat(s, &id),
        PaletteEntry::Command(id, _) => match id {
            "sidebar" => s.sidebar.toggle(),
            "inspector" => s.inspector.toggle(),
            "settings" => {
                s.screen = if s.screen == Screen::Settings { Screen::Main } else { Screen::Settings };
            }
            "mark-all-read" => queue_mark_all_read(s),
            "reset-filters" => reset_view_filters(s),
            "next-unread" => move_selection_unseen(s, 1),
            "sign-in" => {
                if s.signed_in {
                    disconnect(s);
                } else {
                    start_signin(s);
                }
            }
            _ => {}
        },
    }
}

fn open_palette(s: &mut State) {
    s.palette_open = true;
    s.palette_edit = TextEdit::new("");
    s.palette_index = 0;
    s.view_menu_open = false;
}

fn palette_overlay(s: &State, width: f32, t: &tok::Theme, k: &Kit) -> Vec<El> {
    if !s.palette_open {
        return Vec::new();
    }
    let items = palette_items(s);
    let active = if items.is_empty() { 0 } else { s.palette_index.min(items.len() - 1) };
    let x = ((width - 560.0) / 2.0).max(8.0);
    let scrim = el()
        .key("palette-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(k.c.scrim)
        .on_press(|st: &mut State| {
            st.palette_open = false;
        });
    let mut panel = col()
        .key("palette-panel")
        .absolute(x, 96.0)
        .w(560.0)
        .radius(12.0)
        .fill(t.bg)
        .px(8.0)
        .py(8.0)
        .gap(4.0)
        .role("dialog")
        .label("Search chats, people, and commands")
        .child(
            TextInput::new(&s.palette_edit)
                .placeholder("Search chats, people, commands…")
                .on_edit(|st: &mut State| &mut st.palette_edit)
                .build(k)
                .key("palette-input")
                .w_full(),
        );
    if items.is_empty() {
        panel = panel.child(
            el()
                .h(36.0)
                .px(8.0)
                .center_y()
                .child(text("No matches.").font(type_::BODY).color(t.text_secondary)),
        );
    }
    for (i, entry) in items.iter().enumerate() {
        let label = palette_entry_label(s, entry);
        let detail = match entry {
            PaletteEntry::Chat(id) => s
                .chats
                .iter()
                .find(|c| &c.id == id)
                .map(|c| {
                    let parts: Vec<String> = [
                        if effective_unread(s, c) { "Unread".to_string() } else { String::new() },
                        c.preview.clone(),
                    ]
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .collect();
                    parts.join(" · ")
                })
                .unwrap_or_default(),
            PaletteEntry::Command(_, _) => "Command".to_string(),
        };
        let row_el = row()
            .key(format!("palette-row-{i}"))
            .h(36.0)
            .w_full()
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .fill(if i == active { t.press } else { Color::TRANSPARENT })
            .hover(t.hover)
            .role("button")
            .label(label.clone())
            .on_press(move |st: &mut State| {
                let items = palette_items(st);
                if let Some(entry) = items.get(i).cloned() {
                    activate_palette_entry(st, entry);
                }
            })
            .child(text(label).font(type_::BODY).color(t.text).truncate())
            .child(text(detail).font(type_::BODY).color(t.text_secondary).truncate());
        panel = panel.child(row_el);
    }
    panel = panel.child(
        el()
            .h(24.0)
            .px(8.0)
            .center_y()
            .child(text("↑↓ choose · Enter open · Esc close").font(type_::BODY).color(t.text_secondary)),
    );
    vec![scrim, panel]
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let k = kit(dark);
    let mention_chats = s.messages.values().filter(|ms| ms.iter().any(|m| m.mentions_me)).count();
    let saved_chats = s.messages.values().filter(|ms| ms.iter().any(|m| m.pinned)).count();
    let mentions_label = format!("Mentions ({mention_chats})");
    let saved_label = format!("Saved ({saved_chats})");

    let mut overlay: Vec<El> = Vec::new();
    let sections = sidebar_sections(s);
    let mut visible: Vec<&Chat> = Vec::new();
    let mut breaks: Vec<TabBreak> = Vec::new();
    for (key, name, ids) in sections.iter() {
        let collapsed = s.collapsed_sections.contains(key);
        let mark = if collapsed {
            let n = ids
                .iter()
                .filter(|id| s.chats.iter().find(|c| &c.id == *id).map(|c| effective_unread(s, c)) == Some(true))
                .count();
            if n > 0 {
                Some(format!("{n} unread"))
            } else {
                None
            }
        } else {
            None
        };
        breaks.push(TabBreak::new(
            format!("section-{key}"),
            visible.len(),
            collapsible_section_header(key, name, collapsed, mark, &t),
            28.0,
        ));
        if collapsed {
            continue;
        }
        for id in ids {
            if let Some(c) = s.chats.iter().find(|c| &c.id == id) {
                visible.push(c);
            }
        }
    }
    let sidebar_body = TabStrip::new("chat-tabs", TabOrientation::Vertical)
        .label("Chats")
        .fill(t.bg)
        .active(s.selected.as_deref())
        .breaks(breaks)
        .tabs(visible.iter().map(|c| {
            let is_sel = s.selected.as_deref() == Some(c.id.as_str());
            let menu_id = c.id.clone();
            let mut item = TabItem::new(c.id.clone(), c.title.clone())
                .closable(false)
                .pinned(s.pinned_chats.contains(&c.id))
                .avatar(chat_avatar_el(c, &s.own_id, &s.own_name, 16.0, k, &s.images))
                .decorate(move |el, _| {
                    el.on_secondary_press(move |st: &mut State, ev: PointerPress, _tx: &mut Tx| {
                        st.chat_menu = Some((menu_id.clone(), ev));
                    })
                });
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
                if c.muted { "Muted".to_string() } else { String::new() },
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
            } else if (c.unread || s.manual_unread.contains(&c.id)) && !c.muted {
                Some(TabItemStatus::Unread)
            } else {
                None
            };
            if status.is_some() {
                item = item.status(status);
            }
            item
        }))
        .drag_state(&s.tab_drag, |s: &mut State| &mut s.tab_drag)
        .tear_out(Some(TearOutSpec { detach_distance: 48.0, reattach_distance: 24.0, lone: false }))
        .on_select(|st: &mut State, id, _tx| select_chat(st, id))
        .on_reorder(reorder_chat_tab)
        .on_tear_out(tear_out_chat)
        .on_double_click(toggle_pin_chat)
        .build(k)
        .key("chat-list")
        .w_full()
        .grow(1.0);
    let mut chat_tab_menu = context_menu("chat-tab-menu", sidebar_body, s.chat_menu.as_ref().map(|(_, p)| *p))
        .label("Chat")
        .min_width(180.0)
        .on_close(|st: &mut State| st.chat_menu = None);
    if let Some((menu_chat_id, _)) = s.chat_menu.clone() {
        if let Some(menu_chat) = s.chats.iter().find(|c| c.id == menu_chat_id).cloned() {
            let pinned = s.pinned_chats.contains(&menu_chat.id);
            let pin_id = menu_chat.id.clone();
            chat_tab_menu = chat_tab_menu.item(
                MenuItem::new(if pinned { "Unpin chat" } else { "Pin chat" })
                    .key("chat-menu-pin")
                    .on_select(move |st: &mut State| {
                        if !st.pinned_chats.remove(&pin_id) {
                            st.pinned_chats.insert(pin_id.clone());
                        }
                        st.chat_menu = None;
                    }),
            );
            let mark_id = menu_chat.id.clone();
            chat_tab_menu = chat_tab_menu.item(
                MenuItem::new("Mark as read")
                    .key("chat-menu-mark-read")
                    .disabled(!effective_unread(s, &menu_chat))
                    .on_select(move |st: &mut State| {
                        st.chat_menu = None;
                        queue_mark_read(st, &mark_id);
                    }),
            );
            let unread_id = menu_chat.id.clone();
            let is_archived = s.archived_chats.contains(&menu_chat.id);
            let is_hidden = chat_is_hidden(s, &menu_chat);
            chat_tab_menu = chat_tab_menu.item(
                MenuItem::new("Mark as unread")
                    .key("chat-menu-mark-unread")
                    .disabled(effective_unread(s, &menu_chat))
                    .on_select(move |st: &mut State| {
                        st.manual_unread.insert(unread_id.clone());
                        st.chat_menu = None;
                    }),
            );
            let hide_id = menu_chat.id.clone();
            chat_tab_menu = chat_tab_menu.item(
                MenuItem::new("Hide until reply")
                    .key("chat-menu-hide")
                    .disabled(is_hidden)
                    .on_select(move |st: &mut State| hide_chat_until_reply(st, &hide_id)),
            );
            let arch_id = menu_chat.id.clone();
            chat_tab_menu = chat_tab_menu.item(
                MenuItem::new(if is_archived { "Unarchive" } else { "Archive" })
                    .key("chat-menu-archive")
                    .on_select(move |st: &mut State| set_archived(st, &arch_id, !is_archived)),
            );
            let tear_id = menu_chat.id.clone();
            chat_tab_menu = chat_tab_menu.item(
                MenuItem::new("Open in new window")
                    .key("chat-menu-tear-out")
                    .on_select_tx(move |st: &mut State, tx: &mut Tx| {
                        st.chat_menu = None;
                        tear_out_chat(
                            st,
                            TabTearOut {
                                id: tear_id.clone(),
                                index: 0,
                                offset: [0.0, 0.0],
                                window_point: None,
                                screen_point: None,
                            },
                            tx,
                        );
                    }),
            );
        }
    }
    let sidebar_body = chat_tab_menu.build(k, &mut overlay).w_full().h_full().grow(1.0);

    let view_trigger = row()
        .key("view-options-trigger")
        .w_full()
        .h(28.0)
        .mt(8.0)
        .px(8.0)
        .center_y()
        .radius(6.0)
        .hover(t.hover)
        .press(t.press)
        .role("button")
        .label("View options")
        .on_press(|st: &mut State| {
            st.view_menu_open = !st.view_menu_open;
            st.palette_open = false;
        })
        .child(text("View options".to_string()).font(type_::BODY).color(t.text_secondary));
    let any_unread = s.chats.iter().any(|c| effective_unread(s, c));
    let filters_active = s.unread_only || s.quick_mentions || s.quick_saved || s.hide_muted || !s.search_edit.text.trim().is_empty();
    let view_menu = Menu::new("view-options-menu")
        .label("View options")
        .trigger(view_trigger)
        .open(s.view_menu_open)
        .min_width(230.0)
        .on_close(|st: &mut State| st.view_menu_open = false)
        .item(
            MenuItem::new("Group by sections")
                .key("view-group-sections")
                .checked(s.view_grouping == ViewGrouping::Sections)
                .on_select(|st: &mut State| st.view_grouping = ViewGrouping::Sections),
        )
        .item(
            MenuItem::new("Group by status")
                .key("view-group-status")
                .checked(s.view_grouping == ViewGrouping::Status)
                .on_select(|st: &mut State| st.view_grouping = ViewGrouping::Status),
        )
        .item(
            MenuItem::new("All chats (flat)")
                .key("view-group-flat")
                .checked(s.view_grouping == ViewGrouping::Flat)
                .on_select(|st: &mut State| st.view_grouping = ViewGrouping::Flat),
        )
        .separator()
        .item(
            MenuItem::new("Sort by manual order")
                .key("view-sort-manual")
                .checked(s.view_sort == ViewSort::Manual)
                .on_select(|st: &mut State| st.view_sort = ViewSort::Manual),
        )
        .item(
            MenuItem::new("Sort by last updated")
                .key("view-sort-updated")
                .checked(s.view_sort == ViewSort::Updated)
                .on_select(|st: &mut State| st.view_sort = ViewSort::Updated),
        )
        .item(
            MenuItem::new("Sort by attention first")
                .key("view-sort-attention")
                .checked(s.view_sort == ViewSort::Attention)
                .on_select(|st: &mut State| st.view_sort = ViewSort::Attention),
        )
        .separator()
        .item(
            MenuItem::new("Hide muted chats")
                .key("view-hide-muted")
                .checked(s.hide_muted)
                .on_select(|st: &mut State| st.hide_muted = !st.hide_muted),
        )
        .separator()
        .item(
            MenuItem::new("Mark all as read")
                .key("view-mark-all-read")
                .disabled(!any_unread)
                .on_select(|st: &mut State| queue_mark_all_read(st)),
        )
        .item(
            MenuItem::new("Reset filters")
                .key("view-reset-filters")
                .disabled(!filters_active)
                .on_select(|st: &mut State| reset_view_filters(st)),
        );
    let view_trigger = view_menu.build(k, &mut overlay);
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
                .child(action_row("Sign in", s.screen == Screen::SignIn || s.screen == Screen::Welcome, &t, |s| {
                    if s.screen == Screen::SignIn {
                        cancel_signin(s);
                    } else {
                        start_signin(s);
                    }
                }))
                .child(action_row("Settings", s.screen == Screen::Settings, &t, |s| {
                    s.screen = if s.screen == Screen::Settings { Screen::Main } else { Screen::Settings }
                }))
                .child(action_row("Search chats…", s.palette_open, &t, open_palette)),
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
        .child(view_trigger)
        .child(
            col()
                .key("quick-views")
                .w_full()
                .mt(10.0)
                .child(section_header("Quick views", &t))
                .child(action_row(&mentions_label, s.quick_mentions, &t, toggle_mentions))
                .child(action_row(&saved_label, s.quick_saved, &t, toggle_saved)),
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
    let mut selected_messages: Vec<Message> = selected_chat
        .map(|c| s.messages.get(&c.id).cloned().unwrap_or_default())
        .unwrap_or_default();
    selected_messages.sort_by_key(|m| client::arrival_ms(&m.arrival).unwrap_or(0));

    let inspector: Option<El> = if s.screen == Screen::Main && selected_chat.is_some() {
        let chat = selected_chat.unwrap();
        let add_trigger = el()
            .key("inspector-add")
            .size(28.0, 28.0)
            .radius(6.0)
            .center()
            .hover(k.c.hover)
            .press(k.c.pressed)
            .hover_motion(Anim::INSTANT, Anim::INSTANT)
            .role("button")
            .label("Add tab")
            .help("Add tab")
            .on_press(|st: &mut State, _tx: &mut Tx| {
                st.inspector_add_open = !st.inspector_add_open;
                st.inspector_menu = None;
            })
            .child(icon(&ic::PLUS, 16.0).color(k.c.icon_muted));
        let closed_tabs: Vec<InspectorTab> = InspectorTab::ALL
            .into_iter()
            .filter(|t| !s.inspector_tabs.contains(t))
            .collect();
        let add_entries: Vec<InspectorTab> = if closed_tabs.is_empty() {
            InspectorTab::ALL.to_vec()
        } else {
            closed_tabs
        };
        let mut add_menu = Menu::new("inspector-add-menu")
            .label("Add tab")
            .trigger(add_trigger)
            .open(s.inspector_add_open)
            .min_width(160.0)
            .on_close(|st: &mut State| st.inspector_add_open = false);
        for tab in add_entries {
            add_menu = add_menu.item(
                MenuItem::new(tab.name())
                    .key(format!("inspector-add-{}", tab.id()))
                    .icon(tab.icon())
                    .on_select(move |st: &mut State| open_inspector_tab(st, tab)),
            );
        }
        let add_trigger = add_menu.build(k, &mut overlay);
        let add_trigger = row()
            .key("inspector-add-slot")
            .w(52.0)
            .h(28.0)
            .center_y()
            .child(add_trigger)
            .child(el().key("inspector-add-toggle-gap").w(24.0).h(28.0));
        let active_tab_id = if s.inspector_tabs.contains(&s.tab) { Some(s.tab.id()) } else { None };
        let tabs = TabStrip::new("inspector-tabs", TabOrientation::Horizontal)
            .label("Inspector")
            .fill(k.c.bg_base)
            .overflow(TabOverflow::ShrinkThenScroll {
                min_width: 72.0,
                max_width: 224.0,
                pinned_width: 36.0,
                fade_width: 24.0,
            })
            .gap(6.0)
            .trailing_action(add_trigger)
            .trailing_width(52.0)
            .viewport_width(Some((s.inspector.width() - 40.0).max(0.0)))
            .active(active_tab_id)
            .tabs(s.inspector_tabs.iter().map(|tab| {
                let tab = *tab;
                TabItem::new(tab.id(), tab.name())
                    .icon(tab.icon())
                    .marked(s.inspector_menu.map(|(t, _)| t == tab).unwrap_or(false))
                    .decorate(move |el, _| {
                        el.on_secondary_press(move |st: &mut State, ev: PointerPress, _tx: &mut Tx| {
                            st.inspector_menu = Some((tab, ev));
                            st.inspector_add_open = false;
                        })
                    })
            }))
            .drag_state(&s.inspector_tab_drag, |s: &mut State| &mut s.inspector_tab_drag)
            .close_icon(&ic::XMARK_SMALL)
            .on_select(|st: &mut State, id, _tx| {
                if let Some(tab) = InspectorTab::from_id(id) {
                    st.tab = tab;
                }
            })
            .on_close(close_inspector_tab)
            .on_reorder(reorder_inspector_tab)
            .build(k);
        let mut tab_menu = context_menu("inspector-tab-menu", tabs, s.inspector_menu.map(|(_, p)| p))
            .label("Inspector tab")
            .min_width(160.0)
            .on_close(|st: &mut State| st.inspector_menu = None);
        if let Some((tab, _)) = s.inspector_menu {
            let has_others = s.inspector_tabs.iter().any(|t| *t != tab);
            let has_after = s
                .inspector_tabs
                .iter()
                .position(|t| *t == tab)
                .map(|idx| idx + 1 < s.inspector_tabs.len())
                .unwrap_or(false);
            tab_menu = tab_menu
                .item(
                    MenuItem::new("Close tab")
                        .key("inspector-tab-close")
                        .on_select(move |st: &mut State| remove_inspector_tab(st, tab)),
                )
                .item(
                    MenuItem::new("Close other tabs")
                        .key("inspector-tab-close-others")
                        .disabled(!has_others)
                        .on_select(move |st: &mut State| close_other_inspector_tabs(st, tab)),
                )
                .item(
                    MenuItem::new("Close tabs to the right")
                        .key("inspector-tab-close-right")
                        .disabled(!has_after)
                        .on_select(move |st: &mut State| close_inspector_tabs_right(st, tab)),
                );
        }
        let tabs = tab_menu.build(k, &mut overlay);
        let mut body = col().key("inspector-body").w_full().gap(6.0);
        let mut search_field: Option<El> = None;
        if s.inspector_tabs.is_empty() {
            for tab in InspectorTab::ALL {
                body = body.child(
                    el()
                        .key(format!("inspector-launch-{}", tab.id()))
                        .w_full()
                        .h(28.0)
                        .px(8.0)
                        .gap(8.0)
                        .center_y()
                        .radius(6.0)
                        .hover(t.hover)
                        .press(t.press)
                        .child(icon(tab.icon(), 16.0).color(t.text_secondary))
                        .child(text(tab.name().to_string()).font(ACTION_STYLE).color(t.text))
                        .on_press(move |st: &mut State| open_inspector_tab(st, tab)),
                );
            }
        }
        let shown_tab = (!s.inspector_tabs.is_empty()).then_some(s.tab);
        match shown_tab {
            Some(InspectorTab::People) => {
                body = if chat.members.is_empty() {
                    body.child(text("No member list loaded for this chat.").font(type_::BODY).color(t.text_secondary))
                } else {
                    let mut seen_names = HashSet::new();
                    body.children(
                        chat.members
                            .iter()
                            .filter(|p| seen_names.insert(p.name.clone()))
                            .map(|p| {
                                row()
                                    .gap(8.0)
                                    .center_y()
                                    .child(person_avatar_el(&p.id, &p.name, 20.0, k, &s.images))
                                    .child(text(p.name.clone()).font(type_::BODY).color(t.text).truncate())
                            }),
                    )
                };
            }
            Some(InspectorTab::Search) => {
                let q = s.inspect_edit.text.trim().to_lowercase();
                search_field = Some(
                    TextInput::new(&s.inspect_edit)
                        .placeholder(if s.search_server { "Search all chats" } else { "Search downloads" })
                        .on_edit(|st: &mut State| &mut st.inspect_edit)
                        .build(k)
                        .key("inspect-search")
                        .w_full(),
                );
                let mut mode_row = row().key("search-mode").gap(6.0).w_full();
                mode_row = mode_row.child(filter_pill("This chat", !s.search_server, &t, |st: &mut State| {
                    st.search_server = false;
                }));
                mode_row = mode_row.child(filter_pill("Everywhere", s.search_server, &t, |st: &mut State| {
                    st.search_server = true;
                    st.server_query_done.clear();
                    st.server_hits.clear();
                    st.server_error.clear();
                }));
                body = body.child(mode_row);
                if s.search_server {
                    if s.server_loading {
                        body = body.child(
                            row()
                                .gap(8.0)
                                .center_y()
                                .child(Spinner::new().build(k))
                                .child(text("Searching…").font(type_::BODY).color(t.text_secondary)),
                        );
                    } else if !s.server_error.is_empty() {
                        body = body.child(text(s.server_error.clone()).font(type_::BODY).color(t.text_secondary));
                    } else if s.server_hits.is_empty() {
                        body = body.child(text("No results on the server.").font(type_::BODY).color(t.text_secondary));
                    } else {
                        body = body.children(s.server_hits.iter().map(|h| {
                            let title = s
                                .chats
                                .iter()
                                .find(|c| c.id == h.chat_id)
                                .map(|c| c.title.clone())
                                .filter(|x| !x.is_empty())
                                .unwrap_or_else(|| if h.chat_title.is_empty() { "Chat".to_string() } else { h.chat_title.clone() });
                            let sub = format!("{} · {}", h.sender_name, fmt_ts(&h.sent_at));
                            let target = h.chat_id.clone();
                            col()
                                .key(format!("sh-{}", h.id))
                                .gap(1.0)
                                .child(text(title).font(type_::BODY).color(t.text).truncate())
                                .child(text(sub).font(type_::BODY).color(t.text_secondary).truncate())
                                .child(text(html::one_line(&h.snippet)).font(type_::BODY).color(t.text_secondary).truncate())
                                .on_press(move |st: &mut State| {
                                    if !target.is_empty() {
                                        st.selected = Some(target.clone());
                                        st.screen = Screen::Main;
                                        st.needs_fetch = true;
                                    }
                                })
                        }));
                    }
                } else {
                    let hits: Vec<&Message> = selected_messages
                        .iter()
                        .filter(|m| {
                            q.is_empty()
                                || html::plain_text(&m.html).to_lowercase().contains(&q)
                                || m.sender_name.to_lowercase().contains(&q)
                        })
                        .collect();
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
            }
            Some(InspectorTab::Shared) => {
                let pills: Vec<(&str, SharedTab)> = vec![
                    ("All", SharedTab::All),
                    ("Files", SharedTab::Files),
                    ("Links", SharedTab::Links),
                    ("Media", SharedTab::Media),
                ];
                let mut head = row().key("shared-filters").gap(6.0).w_full();
                for (label, tab) in pills {
                    let active = s.shared_tab == tab;
                    head = head.child(filter_pill(label, active, &t, move |st: &mut State| st.shared_tab = tab));
                }
                body = body
                    .child(head)
                    .child(
                        TextInput::new(&s.shared_edit)
                            .placeholder("Filter shared")
                            .on_edit(|st: &mut State| &mut st.shared_edit)
                            .build(k)
                            .key("shared-filter")
                            .w_full(),
                    );
                let q = s.shared_edit.text.trim().to_lowercase();
                if s.shared_tab == SharedTab::Media {
                    let media_strip = shared_image_strip(s, &selected_messages);
                    let mut seen = HashSet::new();
                    let mut rows: Vec<El> = Vec::new();
                    for m in &selected_messages {
                        let name = if m.sender_name.is_empty() { "Unknown".to_string() } else { m.sender_name.clone() };
                        for chunk in parsed_message(s, m).chunks {
                            if let Chunk::Image(url) = chunk {
                                if !seen.insert(url.clone()) {
                                    continue;
                                }
                                if !q.is_empty() && !name.to_lowercase().contains(&q) && !url.to_lowercase().contains(&q) {
                                    continue;
                                }
                                let sub = format!("{name} · {}", fmt_ts(&m.arrival));
                                let url_key = url.clone();
                                let strip_for_row = media_strip.clone();
                                let at_for_row = media_strip.iter().position(|(_, u)| u == &url).unwrap_or(0);
                                let thumb = if let Some(px) = s.images.get(&url) {
                                    el().key(format!("media-thumb-{}", m.id)).pixels_fit(px, SurfaceFit::Fit).w(56.0).h(40.0).radius(4.0).cursor(Cursor::ZoomIn)
                                } else {
                                    el().key(format!("media-thumb-{}", m.id)).w(56.0).h(40.0).radius(4.0).fill(t.control_track)
                                };
                                rows.push(
                                    row()
                                        .key(format!("media-{}", m.id))
                                        .gap(8.0)
                                        .center_y()
                                        .child(thumb)
                                        .child(text(sub).font(type_::BODY).color(t.text_secondary).truncate())
                                        .on_press(move |st: &mut State, tx: &mut Tx| {
                                            if st.images.contains_key(&url_key) {
                                                open_image_viewing(st, tx, strip_for_row.clone(), at_for_row);
                                            }
                                        }),
                                );
                            }
                        }
                    }
                    body = if rows.is_empty() {
                        body.child(text("No media in loaded messages.").font(type_::BODY).color(t.text_secondary))
                    } else {
                        body.children(rows)
                    };
                } else if let Some(items) = s.shared.get(&chat.id) {
                    let hits: Vec<&domain::SharedItem> = items
                        .iter()
                        .filter(|it| {
                            (s.shared_tab == SharedTab::All
                                || (s.shared_tab == SharedTab::Files && it.kind == "file")
                                || (s.shared_tab == SharedTab::Links && it.kind == "link"))
                                && (q.is_empty()
                                    || it.title.to_lowercase().contains(&q)
                                    || it.url.to_lowercase().contains(&q)
                                    || it.shared_by.to_lowercase().contains(&q))
                        })
                        .collect();
                    body = if hits.is_empty() {
                        body.child(text("No shared items found.").font(type_::BODY).color(t.text_secondary))
                    } else {
                        body.children(hits.iter().map(|it| {
                            let when = format!("{} {}", fmt_day(&it.shared_date), fmt_ts(&it.shared_date));
                            let sub = [it.shared_by.clone(), when]
                                .into_iter()
                                .filter(|x| !x.trim().is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ");
                            let url_key = it.url.clone();
                            let kind_label = if it.kind == "file" { "File" } else { "Link" };
                            col()
                                .key(format!("shared-{}", it.url))
                                .gap(1.0)
                                .child(text(format!("{kind_label} · {}", it.title)).font(type_::BODY).color(t.text).truncate())
                                .child(text(sub).font(type_::BODY).color(t.text_secondary).truncate())
                                .on_press(move |_st: &mut State, tx: &mut Tx| {
                                    let _ = tx.open_url(&url_key);
                                })
                        }))
                    };
                } else if s.shared_loading.contains(&chat.id) {
                    body = body.child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(Spinner::new().build(k))
                            .child(text("Loading shared items").font(type_::BODY).color(t.text_secondary)),
                    );
                } else {
                    let mut seen = HashSet::new();
                    let mut links: Vec<&domain::Link> = Vec::new();
                    for m in &selected_messages {
                        for link in &m.links {
                            if seen.insert(link.url.clone()) {
                                links.push(link);
                            }
                        }
                    }
                    body = if s.shared_tab == SharedTab::Files {
                        body.child(text("No files in loaded messages.").font(type_::BODY).color(t.text_secondary))
                    } else if links.is_empty() {
                        body.child(text("No links in loaded messages.").font(type_::BODY).color(t.text_secondary))
                    } else {
                        body.children(links.iter().map(|l| {
                            let url_key = l.url.clone();
                            col()
                                .key(format!("link-{}", l.url))
                                .gap(1.0)
                                .child(text(l.text.clone()).font(type_::BODY).color(t.text).truncate())
                                .child(text(l.url.clone()).font(type_::BODY).color(t.text_secondary).truncate())
                                .on_press(move |_st: &mut State, tx: &mut Tx| {
                                    let _ = tx.open_url(&url_key);
                                })
                        }))
                    };
                }
            }
            None => {}
        }
        let card = col()
            .key("inspector-card")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .radius(10.0)
            .fill(k.c.bg_base)
            .child(
                col()
                    .key("inspector")
                    .w_full()
                    .h_full()
                    .min_h(0.0)
                    .gap(10.0)
                    .px(12.0)
                    .py(16.0)
                    .clip_rounded(10.0)
                    .child(tabs)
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
            );
        Some(
            col()
                .key("inspector-frame")
                .w_full()
                .h_full()
                .pl(8.0)
                .pr(8.0)
                .pb(8.0)
                .child(k.elevate(card, &k.elevation.raised)),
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
                text(format!("Session expiry: {}", fmt_epoch(&s.session_expiry)))
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(small_button(
                if s.notifications_enabled { "Notifications: On" } else { "Notifications: Off" },
                dark,
                toggle_notifications,
            ))
            .child(
                text("Live mode: read, mark-read, send, react, reply, edit, and delete.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                row()
                    .gap(8.0)
                    .child(small_button("Back to chats", dark, |st| st.screen = Screen::Main))
                    .child(small_button("Sign in", dark, start_signin))
                    .child(if s.signed_in {
                        small_button("Disconnect", dark, disconnect)
                    } else {
                        el()
                    }),
            )
            .child(text(s.status.clone()).font(type_::BODY).color(t.text_secondary)),
        Screen::Welcome => col()
            .key("welcome")
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .center()
            .gap(12.0)
            .px(24.0)
            .py(24.0)
            .child(text("Welcome to OpenTeams Rune").font(type_::TITLE).color(t.text))
            .child(
                text("A fast, native home for your Microsoft Teams chats.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                text("1. Sign in with your Microsoft account in the built-in page.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                text("2. Your session is stored only in this app's item in your Mac Keychain.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                text("3. Your chats load here and stay current; sending and reactions work too.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(small_button("Sign in with Microsoft", dark, start_signin))
            .child(
                text("Unofficial client: it uses the private Teams web APIs, which can change without notice.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(if s.status.is_empty() {
                el()
            } else {
                text(s.status.clone()).font(type_::BODY).color(t.text_secondary)
            }),
        Screen::SignIn => {
            let signed_in_now = s.session.is_some();
            let waiting = !signed_in_now && !s.signin_timed_out;
            let subtitle = if signed_in_now && s.fetching {
                "All done here. Your chats open as soon as the first load lands."
            } else if signed_in_now {
                "You are already signed in."
            } else if s.signin_timed_out {
                "The sign-in page did not finish in time. Retry loads it again."
            } else {
                "Finish signing in in the page below. This screen continues on its own when Microsoft hands back your session."
            };
            let show_spinner = waiting || (signed_in_now && s.fetching);
            let body = if signed_in_now {
                col()
                    .key("signin-done-body")
                    .w_full()
                    .gap(10.0)
                    .child(text(format!("Signed in as {}", s.account_label)).font(type_::TITLE).color(t.text))
                    .child(
                        text("Your session is saved in this app's item in your Mac Keychain.")
                            .font(type_::BODY)
                            .color(t.text_secondary),
                    )
            } else {
                col()
                    .key("signin-web-body")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .gap(10.0)
                    .child(
                        text(SIGNIN_NOTE)
                            .font(type_::BODY)
                            .color(t.text_secondary),
                    )
                    .child(
                        el()
                            .key("signin-slot")
                            .w_full()
                            .grow(1.0)
                            .min_h(240.0)
                            .radius(6.0)
                            .fill(t.control_track)
                            .native_view(&s.slot),
                    )
            };
            let cancel_label = if signed_in_now && !s.fetching { "Back to chats" } else { "Cancel" };
            col()
                .key("signin")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .gap(10.0)
                .px(24.0)
                .py(24.0)
                .child(text("Sign in to Microsoft").font(type_::TITLE).color(t.text))
                .child(text("Step 2 of 2").font(type_::BODY).color(t.text_secondary))
                .child(text(subtitle).font(type_::BODY).color(t.text_secondary))
                .child(body)
                .child(if signed_in_now { el().grow(1.0) } else { el() })
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(if show_spinner { Spinner::new().build(k) } else { el() })
                        .child(
                            text(s.status.clone())
                                .font(type_::BODY)
                                .color(if s.signin_timed_out { t.text } else { t.text_secondary }),
                        ),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(small_button(cancel_label, dark, cancel_signin))
                        .child(if s.signin_timed_out {
                            small_button("Retry sign-in", dark, retry_signin)
                        } else {
                            el()
                        })
                        .child(if signed_in_now && s.fetch_failed {
                            small_button("Retry loading chats", dark, |st| {
                                st.needs_fetch = true;
                                st.next_fetch_at = Instant::now();
                            })
                        } else {
                            el()
                        })
                        .child(if signed_in_now && !s.chats.is_empty() {
                            small_button("Continue to chats", dark, |st| st.screen = Screen::Main)
                        } else {
                            el()
                        }),
                )
        }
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
                .child(small_button("Sign in", dark, start_signin)),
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
                let image_strip = chat_image_strip(s, &selected_messages);
                let viewing_id: Option<String> = s.viewing.as_ref().and_then(|v| v.place()).map(|(id, _)| id.clone());
                let gallery_width = cx.layout_size("timeline").map(|[w, _]| w.clamp(BENTO_BASE, CONTENT_W)).unwrap_or(640.0);
                let mut rows: Vec<El> = Vec::new();
                let mut last_day = String::new();
                let mut prev_own: Option<bool> = None;
                let mut prev_day = String::new();
                let mut after_divider = false;
                for (i, m) in selected_messages.iter().enumerate() {
                    let day = day_key(&m.arrival);
                    if !day.is_empty() && day != last_day {
                        let gap = if rows.is_empty() { 8.0 } else { RHYTHM_L };
                        rows.push(
                            row()
                                .key(format!("day-{day}"))
                                .w_full()
                                .gap(12.0)
                                .center_y()
                                .pt(gap)
                                .child(el().h(1.0).grow(1.0).min_w(24.0).fill(k.c.border_muted))
                                .child(text(fmt_day(&m.arrival)).font(DIVIDER_FONT).color(k.c.text_faint).truncate())
                                .child(el().h(1.0).grow(1.0).min_w(24.0).fill(k.c.border_muted)),
                        );
                        last_day = day.clone();
                        prev_own = None;
                        after_divider = true;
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
                    let joinable = |m: &Message| {
                        let parsed = parsed_message(s, m);
                        parsed.chunks.iter().any(|c| matches!(c, Chunk::Md(t) if !t.trim().is_empty()))
                            && !parsed.chunks.iter().any(|c| matches!(c, Chunk::Image(_)))
                    };
                    let joined_above = own
                        && prev_own == Some(true)
                        && prev_day == day
                        && !after_divider
                        && joinable(m)
                        && selected_messages
                            .get(i.wrapping_sub(1))
                            .filter(|_| i > 0)
                            .is_some_and(|prev| joinable(prev));
                    let joined_below = own
                        && joinable(m)
                        && selected_messages
                            .get(i + 1)
                            .map(|n| is_own(s, n) && day_key(&n.arrival) == day && joinable(n))
                            .unwrap_or(false);
                    let gap = if joined_above {
                        4.0
                    } else if after_divider {
                        RHYTHM_S
                    } else if prev_own.is_none() {
                        8.0
                    } else if own || prev_own == Some(true) {
                        RHYTHM_L
                    } else {
                        RHYTHM_S
                    };
                    let row_el = message_row(
                        m,
                        show_header,
                        joined_above,
                        joined_below,
                        s.msg_menu.as_deref() == Some(m.id.as_str()),
                        own,
                        s,
                        &mut overlay,
                        &s.images,
                        &s.image_failed,
                        viewing_id.as_deref(),
                        &image_strip,
                        gallery_width,
                        &t,
                        k,
                    );
                    rows.push(el().key(format!("gap-{}", m.id)).w_full().pt(gap).child(row_el));
                    prev_own = Some(own);
                    prev_day = day.clone();
                    after_divider = false;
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
                let jump_threshold = cx.layout_size("timeline").map(|[_, h]| h.max(400.0)).unwrap_or(400.0);
                let timeline = col()
                    .key("timeline")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(8.0)
                    .gap(0.0)
                    .selection_group(true)
                    .scroll(ScrollSpec { stick_bottom: true })
                    .on_scroll_tail_gap_if(jump_threshold, |st: &mut State, far: bool| {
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
                        let jump_button = el()
                            .key("jump-latest")
                            .role("button")
                            .label("Jump to latest")
                            .size(32.0, 28.0)
                            .radius(8.0)
                            .center()
                            .fill(k.c.bg_base.alpha(0.92))
                            .shadow(2.0, 8.0, k.c.bg_base)
                            .hover(k.c.hover)
                            .press(k.c.pressed)
                            .hover_motion(Anim::INSTANT, Anim::INSTANT)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                let _ = &st;
                                tx.scroll_into_view(key.clone());
                            })
                            .child(icon(&ARROW_DOWN_LEGACY, 16.0).color(k.c.text_base));
                        wrap = wrap.child(
                            row()
                                .key("jump-centre")
                                .w_full()
                                .pin(Some(0.0), None, Some(0.0), Some(42.0))
                                .justify_center()
                                .child(k.elevate(jump_button, &k.elevation.raised)),
                        );
                    }
                }
                let composer_el = if s.session.is_some() {
                    let fill = if dark { k.c.layer_01 } else { k.c.bg_base };
                    let mut card = col()
                        .key("composer")
                        .role("form")
                        .w_full()
                        .min_h(88.0)
                        .corners([COMPOSER_RADIUS; 4])
                        .preserve_focus_on_press(true)
                        .press_on_down()
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            if !st.composer_edit.focused {
                                let end = st.composer_edit.text.len();
                                st.composer_edit.set_selection(end, end);
                                st.composer_edit.focused = true;
                            }
                            tx.focus("prompt", false);
                        });
                    if let Some(rep) = &s.replying_to {
                        let rtext = format!("Replying to {}: {}", rep.sender_name, html::one_line(&html::plain_text(&rep.html)));
                        card = card.child(
                            row()
                                .key("reply-bar")
                                .gap(8.0)
                                .center_y()
                                .w_full()
                                .px(16.0)
                                .pt(10.0)
                                .child(text(rtext).font(type_::BODY).color(t.text_secondary).truncate().grow(1.0))
                                .child(
                                    row()
                                        .key("reply-clear")
                                        .role("button")
                                        .label("Cancel reply")
                                        .size(20.0, 20.0)
                                        .center()
                                        .radius(4.0)
                                        .hover(k.c.hover)
                                        .press(k.c.pressed)
                                        .hover_motion(Anim::INSTANT, Anim::INSTANT)
                                        .focus_ring(2.0, -2.0, k.c.border_focus)
                                        .on_press(|st: &mut State| st.replying_to = None)
                                        .child(icon(&ic::XMARK_SMALL, 16.0).color(k.c.icon_muted)),
                                ),
                        );
                    }
                    let fade = !s.composer_edit.text.is_empty();
                    let field = rune::text_input(&s.composer_edit, PROMPT_STYLE)
                        .key("prompt")
                        .pl(16.0)
                        .pr(4.0)
                        .pt(16.0)
                        .pb(8.0)
                        .color(k.c.text_base)
                        .w_full()
                        .min_h(44.0)
                        .animate_edit_layout()
                        .placeholder(if s.editing_id.is_some() { "Edit message" } else { "Type a message" }, k.c.text_faint)
                        .caret(k.c.text_base, k.c.hover)
                        .dir(rune::Direction::Auto)
                        .dir_by_paragraph()
                        .on_edit(|st: &mut State| &mut st.composer_edit)
                        .on_submit(|st: &mut State, tx: &mut Tx| {
                            if !tx.key_repeat() {
                                submit_composer(st);
                            }
                        });
                    let mut clip = col().key("prompt-clip").w_full();
                    if fade {
                        clip = clip.clip_fade_linear(0.0, 0.0, 0.0, 8.0);
                    }
                    let mut vp = col()
                        .key("editor-scroll")
                        .w_full()
                        .max_h(COMPOSER_MAX_H)
                        .shrink()
                        .scroll(ScrollSpec::default())
                        .scroll_fade(rune::ScrollFade::feather(16.0).end_only())
                        .scroll_margin(16.0);
                    if fade {
                        vp = vp.clip_fade_linear(0.0, 16.0, 0.0, 0.0);
                    }
                    let editor = col()
                        .key("editor")
                        .w_full()
                        .shrink()
                        .child(
                            vp.child(
                                col()
                                    .key("editor-pad")
                                    .w_full()
                                    .pr(8.0)
                                    .child(clip.child(field)),
                            )
                            .scroll_bar_styled(ScrollBarStyle::from_kit(k)),
                        );
                    let emoji_face = TextStyle::new(16.0, 440.0).lh(20.0);
                    let emoji_button = el()
                        .key("emoji-button")
                        .role("button")
                        .label("Insert emoji")
                        .expanded(s.emoji_open)
                        .size(28.0, 28.0)
                        .radius(6.0)
                        .center()
                        .hover(k.c.hover)
                        .press(k.c.pressed)
                        .hover_motion(Anim::INSTANT, Anim::INSTANT)
                        .focus_ring(2.0, -2.0, k.c.border_focus)
                        .on_press(|st: &mut State| st.emoji_open = !st.emoji_open)
                        .child(match s.images.get(&emoji::cdn_url("grinningfacewithsmilingeyes")) {
                            Some(px) => el().size(18.0, 18.0).pixels_fit(px, SurfaceFit::Fill),
                            None => text("😄".to_string()).font(emoji_face),
                        });
                    let toolbar = row()
                        .key("toolbar")
                        .h(44.0)
                        .px(8.0)
                        .gap(2.0)
                        .center_y()
                        .w_full()
                        .child(emoji_button)
                        .child(rune::spacer().key("room").h(28.0).min_w(0.0).grow(1.0))
                        .child(el().key("submit-slot").size(28.0, 28.0).child(submit_button_el(s, dark, k)));
                    card = card.child(editor);
                    if s.emoji_open {
                        let mut panel_rows: Vec<El> = Vec::new();
                        for (row_at, chunk) in emoji::PICKER.chunks(12).enumerate() {
                            let mut cells: Vec<El> = Vec::new();
                            for (cell_at, entry) in chunk.iter().enumerate() {
                                let (pack_key, ch): (&'static str, &'static str) = *entry;
                                let url = emoji::cdn_url(pack_key);
                                let face = match s.images.get(&url) {
                                    Some(px) => el().size(20.0, 20.0).pixels_fit(px, SurfaceFit::Fill),
                                    None => el().size(20.0, 20.0).radius(4.0).fill(k.c.hover),
                                };
                                cells.push(
                                    el()
                                        .key(format!("emoji-{}-{cell_at}", row_at * 12 + cell_at))
                                        .role("button")
                                        .label(ch.to_string())
                                        .size(28.0, 28.0)
                                        .radius(6.0)
                                        .center()
                                        .hover(k.c.hover)
                                        .press(k.c.pressed)
                                        .hover_motion(Anim::INSTANT, Anim::INSTANT)
                                        .on_press(move |st: &mut State| insert_emoji(st, ch))
                                        .child(face),
                                );
                            }
                            panel_rows.push(row().key(format!("emoji-row-{row_at}")).gap(2.0).children(cells));
                        }
                        card = card.child(
                            col()
                                .key("emoji-panel")
                                .w_full()
                                .px(8.0)
                                .pt(8.0)
                                .child(
                                    col()
                                        .key("emoji-scroll")
                                        .w_full()
                                        .max_h(150.0)
                                        .gap(2.0)
                                        .scroll(ScrollSpec::default())
                                        .children(panel_rows)
                                        .scroll_bar_styled(ScrollBarStyle::from_kit(k)),
                                ),
                        );
                    }
                    card = card.child(toolbar);
                    let card = k.elevate(card.fill(fill).clip_soft(0.0), &k.elevation.raised);
                    col().key("composer-dock").w_full().center().child(card)
                } else {
                    el()
                };
                col()
                    .key("conversation")
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .gap(8.0)
                    .px(12.0)
                    .pt(16.0)
                    .pb(12.0)
                    .child(text(subtitle).font(type_::BODY).color(t.text_secondary).truncate())
                    .child(wrap)
                    .child(composer_el)
            }
        },
    };

    let toolbar_title = match s.screen {
        Screen::Welcome => "Welcome".to_string(),
        Screen::Settings => "Settings".to_string(),
        Screen::SignIn => "Sign in to Teams".to_string(),
        Screen::Main => selected_chat
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "OpenTeams".to_string()),
    };
    let toolbar = Toolbar::new().title(toolbar_title);
    let side_toggle: Option<El> = if s.screen == Screen::Main && selected_chat.is_some() {
        let open = s.inspector.is_open();
        let spring = Spring::new(0.3, 0.0);
        Some(
            el()
                .key("side-toggle")
                .pin(None, Some(18.0), Some(20.0), None)
                .motion(spring)
                .help("Toggle inspector")
                .help_keys(["⌘", "⌥", "B"])
                .size(28.0, 28.0)
                .radius(6.0)
                .center()
                .hover(k.c.hover)
                .press(k.c.pressed)
                .hover_motion(Anim::INSTANT, Anim::INSTANT)
                .role("button")
                .label("Toggle inspector")
                .expanded(open)
                .focus_ring(2.0, -2.0, k.c.border_focus)
                .on_press(|st: &mut State| st.inspector.toggle())
                .child(
                    icon(&ic::LAYOUT_RIGHT_FULL, 16.0)
                        .color(k.c.icon_muted)
                        .mirror_in_rtl()
                        .absolute(6.0, 6.0)
                        .opacity(if open { 1.0 } else { 0.0 })
                        .opacity_motion(spring),
                )
                .child(
                    icon(&ic::LAYOUT_RIGHT, 16.0)
                        .color(k.c.icon_muted)
                        .mirror_in_rtl()
                        .absolute(6.0, 6.0)
                        .opacity(if open { 0.0 } else { 1.0 })
                        .opacity_motion(spring),
                ),
        )
    } else {
        None
    };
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
    let split_el = split.build(k);
    let viewer_els = image_viewer(s, cx, k);
    let shell_w = cx.layout_size("shell-root").unwrap_or([1280.0, 820.0])[0];
    let palette_els = palette_overlay(s, shell_w, &t, k);
    if side_toggle.is_none() && overlay.is_empty() && viewer_els.is_empty() && palette_els.is_empty() {
        return split_el;
    }
    let mut root = el().key("shell-root").w_full().h_full().child(split_el);
    if let Some(toggle) = side_toggle {
        root = root.child(toggle.paint_order(1));
    }
    if !overlay.is_empty() {
        root = root.children(overlay);
    }
    if !palette_els.is_empty() {
        root = root.children(palette_els);
    }
    if !viewer_els.is_empty() {
        root = root.children(viewer_els);
    }
    root
}

fn on_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    let m = ev.mods;
    if s.palette_open {
        let items = palette_items(s);
        match ev.key {
            Key::Escape => {
                s.palette_open = false;
                return true;
            }
            Key::Up => {
                if !items.is_empty() {
                    s.palette_index = (s.palette_index + items.len() - 1) % items.len();
                }
                return true;
            }
            Key::Down => {
                if !items.is_empty() {
                    s.palette_index = (s.palette_index + 1) % items.len();
                }
                return true;
            }
            Key::Enter => {
                if !items.is_empty() {
                    let i = s.palette_index.min(items.len() - 1);
                    let entry = items[i].clone();
                    activate_palette_entry(s, entry);
                }
                return true;
            }
            _ => {}
        }
    }
    if (ev.is_command('k') && !m.shift) || (ev.is_command('p') && m.shift) || (ev.is_command('f') && m.shift) {
        if s.palette_open {
            s.palette_open = false;
        } else {
            open_palette(s);
        }
        return true;
    }
    if ev.is_command(',') {
        s.screen = if s.screen == Screen::Settings { Screen::Main } else { Screen::Settings };
        return true;
    }
    if s.screen == Screen::Main {
        if m.ctrl && matches!(ev.key, Key::Tab) {
            move_selection_wrap(s, if m.shift { -1 } else { 1 });
            return true;
        }
        if m.cmd && m.alt && matches!(ev.key, Key::Right | Key::Left) && !m.shift && !m.ctrl {
            move_selection_wrap(s, if ev.key == Key::Right { 1 } else { -1 });
            return true;
        }
        if m.alt && m.shift && !m.cmd && !m.ctrl && matches!(ev.key, Key::Up | Key::Down) {
            move_selection_unseen(s, if ev.key == Key::Up { -1 } else { 1 });
            return true;
        }
        if m.cmd && !m.alt && !m.ctrl && !m.shift {
            for (i, d) in ['1', '2', '3', '4', '5', '6', '7', '8', '9'].iter().enumerate() {
                if ev.is_command(*d) {
                    let flat = visible_flat(s);
                    if let Some(id) = flat.get(i).cloned() {
                        select_chat(s, &id);
                    }
                    return true;
                }
            }
        }
        if ev.is_command('t') && m.shift {
            restore_last_closed(s);
            return true;
        }
        if ev.is_command('w') && m.alt {
            if let Some(id) = s.selected.clone() {
                hide_chat_until_reply(s, &id);
            }
            return true;
        }
    }
    if m.alt && !m.cmd && !m.ctrl && !m.logo && !m.shift && matches!(ev.key, Key::Up | Key::Down) {
        if s.screen == Screen::Main {
            move_selection(s, if ev.key == Key::Up { -1 } else { 1 });
            return true;
        }
        return false;
    }
    if shell::is_sidebar_toggle(ev) {
        s.sidebar.toggle();
        return true;
    }
    if (ev.is_command('b') && ev.mods.alt) || (ev.is_command('r') && ev.mods.shift) {
        s.inspector.toggle();
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        if s.chat_menu.is_some() {
            s.chat_menu = None;
            return true;
        }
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

enum MediaMsg {
    Ready {
        url: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    Failed {
        url: String,
    },
    Session(Box<Session>),
}

enum SharedMsg {
    Loaded {
        chat_id: String,
        items: Vec<domain::SharedItem>,
    },
    Failed {
        chat_id: String,
    },
    Session(Box<Session>),
}

enum HierarchyMsg {
    Loaded(Vec<domain::TeamSection>),
    Failed,
    Session(Box<Session>),
}

enum SearchMsg {
    Loaded {
        query: String,
        hits: Vec<domain::SearchHit>,
    },
    Failed {
        query: String,
        error: String,
    },
    Session(Box<Session>),
}

#[derive(Clone, Copy, PartialEq)]
enum WriteTag {
    Send,
    Edit,
    Other,
}

enum WriteAction {
    Send {
        chat_id: String,
        text: String,
        reply: Option<client::ReplyQuote>,
    },
    React {
        chat_id: String,
        message_id: String,
        key: String,
    },
    Edit {
        chat_id: String,
        message: Message,
        text: String,
    },
    Delete {
        chat_id: String,
        message_id: String,
    },
    MarkRead {
        chat_id: String,
        message: Message,
    },
}

impl WriteAction {
    fn tag(&self) -> WriteTag {
        match self {
            WriteAction::Send { .. } => WriteTag::Send,
            WriteAction::Edit { .. } => WriteTag::Edit,
            _ => WriteTag::Other,
        }
    }
}

enum WriteMsg {
    Done(WriteTag),
    Failed(String),
    Session(Box<Session>),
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
    s.notif_seen.clear();
    s.notif_seeded = false;
    notify::set_badge(None);
    s.badge_value = None;
    match keychain::save_session(&session) {
        Ok(()) => {}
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
    s.signin_timed_out = false;
    if s.status.is_empty() {
        s.status = format!("Signed in as {}. Loading your chats…", s.account_label);
    }
    s.needs_fetch = true;
    s.next_fetch_at = Instant::now();
}

/// Poll hook: drives the sign-in scrape every 2 seconds while its panel is
/// open, drains worker fetch results, and kicks a refresh every 15 seconds
/// or on selection change. Returns true only when visible state changed.
fn now_epoch_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn decode_image(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let img = if img.width() > 1200 || img.height() > 1200 {
        img.thumbnail(1200, 1200)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    Some((w, h, rgba.into_raw()))
}

fn media_credential(
    cred: &Arc<Mutex<Option<client::SkypeCred>>>,
    session: &Session,
) -> Option<client::SkypeCred> {
    if let Some(c) = cred.lock().ok().and_then(|g| g.clone()) {
        if c.expires > now_epoch_secs() {
            return Some(c);
        }
    }
    let fresh = client::skype_credential(&session.directory_token).ok()?;
    if let Ok(mut g) = cred.lock() {
        *g = Some(fresh.clone());
    }
    Some(fresh)
}

fn media_send_ready(tx: &Sender<MediaMsg>, url: &str, bytes: &[u8]) {
    match decode_image(bytes) {
        Some((width, height, rgba)) => {
            let _ = tx.send(MediaMsg::Ready {
                url: url.to_string(),
                width,
                height,
                rgba,
            });
        }
        None => {
            let _ = tx.send(MediaMsg::Failed { url: url.to_string() });
        }
    }
}

fn renew_if_stale(sess: &Session) -> Result<Session, String> {
    let fresh = |s: &Session| {
        !s.search_token.is_empty()
            && !client::token_stale(&s.search_expiry)
            && !s.directory_token.is_empty()
            && !client::token_stale(&s.directory_expiry)
            && !s.graph_token.is_empty()
            && !client::token_stale(&s.graph_expiry)
    };
    if fresh(sess) {
        return Ok(sess.clone());
    }
    static RENEW_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = RENEW_LOCK.lock();
    if let Some(loaded) = keychain::load_session().filter(|s| s.is_signed_in()).filter(|s| fresh(s)) {
        return Ok(loaded);
    }
    let renewed = client::renew_session(sess)?;
    let _ = keychain::save_session(&renewed);
    Ok(renewed)
}

fn shared_worker(chat_id: String, session: Option<Session>, tx: Sender<SharedMsg>) {
    let fail = |tx: &Sender<SharedMsg>| {
        let _ = tx.send(SharedMsg::Failed { chat_id: chat_id.clone() });
    };
    let Some(sess0) = session else {
        fail(&tx);
        return;
    };
    let Ok(mut sess) = renew_if_stale(&sess0) else {
        fail(&tx);
        return;
    };
    if sess.search_token != sess0.search_token {
        let _ = tx.send(SharedMsg::Session(Box::new(sess.clone())));
    }
    match client::shared_items(&sess, &chat_id) {
        Ok(items) => {
            let _ = tx.send(SharedMsg::Loaded { chat_id, items });
        }
        Err(e) if e.contains("401") || e.contains("403") => {
            match client::renew_session(&sess) {
                Ok(r) => {
                    let _ = keychain::save_session(&r);
                    let _ = tx.send(SharedMsg::Session(Box::new(r.clone())));
                    sess = r;
                    match client::shared_items(&sess, &chat_id) {
                        Ok(items) => {
                            let _ = tx.send(SharedMsg::Loaded { chat_id, items });
                        }
                        Err(_) => fail(&tx),
                    }
                }
                Err(_) => fail(&tx),
            }
        }
        Err(_) => fail(&tx),
    }
}

fn search_worker(query: String, session: Option<Session>, tx: Sender<SearchMsg>) {
    let fail = |tx: &Sender<SearchMsg>, error: String| {
        let _ = tx.send(SearchMsg::Failed { query: query.clone(), error });
    };
    let Some(sess0) = session else {
        fail(&tx, "Not signed in".to_string());
        return;
    };
    let Ok(mut sess) = renew_if_stale(&sess0) else {
        fail(&tx, "Session renewal failed".to_string());
        return;
    };
    if sess.search_token != sess0.search_token {
        let _ = tx.send(SearchMsg::Session(Box::new(sess.clone())));
    }
    match client::search_messages(&sess, &query) {
        Ok(hits) => {
            let _ = tx.send(SearchMsg::Loaded { query, hits });
        }
        Err(e) if e.contains("401") || e.contains("403") => {
            match client::renew_session(&sess) {
                Ok(r) => {
                    let _ = keychain::save_session(&r);
                    let _ = tx.send(SearchMsg::Session(Box::new(r.clone())));
                    sess = r;
                    match client::search_messages(&sess, &query) {
                        Ok(hits) => {
                            let _ = tx.send(SearchMsg::Loaded { query, hits });
                        }
                        Err(e2) => fail(&tx, e2),
                    }
                }
                Err(re) => fail(&tx, format!("{e}; renewal: {re}")),
            }
        }
        Err(e) => fail(&tx, e),
    }
}

fn hierarchy_worker(session: Option<Session>, tx: Sender<HierarchyMsg>) {
    let Some(sess0) = session else {
        let _ = tx.send(HierarchyMsg::Failed);
        return;
    };
    let Ok(mut sess) = renew_if_stale(&sess0) else {
        let _ = tx.send(HierarchyMsg::Failed);
        return;
    };
    if sess.graph_token != sess0.graph_token {
        let _ = tx.send(HierarchyMsg::Session(Box::new(sess.clone())));
    }
    match client::teams_channels(&sess) {
        Ok(teams) => {
            let _ = tx.send(HierarchyMsg::Loaded(teams));
        }
        Err(e) if e.contains("401") || e.contains("403") => {
            match client::renew_session(&sess) {
                Ok(r) => {
                    let _ = keychain::save_session(&r);
                    let _ = tx.send(HierarchyMsg::Session(Box::new(r.clone())));
                    sess = r;
                    match client::teams_channels(&sess) {
                        Ok(teams) => {
                            let _ = tx.send(HierarchyMsg::Loaded(teams));
                        }
                        Err(_) => {
                            let _ = tx.send(HierarchyMsg::Failed);
                        }
                    }
                }
                Err(_) => {
                    let _ = tx.send(HierarchyMsg::Failed);
                }
            }
        }
        Err(_) => {
            let _ = tx.send(HierarchyMsg::Failed);
        }
    }
}

fn merge_teams(s: &mut State) {
    for team in s.teams.clone() {
        for ch in &team.channels {
            if let Some(existing) = s.chats.iter_mut().find(|c| c.id == ch.id) {
                if existing.team_name != team.name {
                    existing.team_name = team.name.clone();
                }
            } else {
                s.chats.push(Chat {
                    id: ch.id.clone(),
                    title: ch.name.clone(),
                    thread_type: "channel".to_string(),
                    team_name: team.name.clone(),
                    ..Default::default()
                });
            }
        }
    }
}

fn media_worker(
    url: String,
    cache: cache::Cache,
    cred: Arc<Mutex<Option<client::SkypeCred>>>,
    session: Option<Session>,
    tx: Sender<MediaMsg>,
) {
    let fail = |tx: &Sender<MediaMsg>| {
        let _ = tx.send(MediaMsg::Failed { url: url.clone() });
    };
    if let Some(bytes) = cache.load_image(&url) {
        media_send_ready(&tx, &url, &bytes);
        return;
    }
    if url.starts_with("photo:") || url.starts_with("groupphoto:") {
        let Some(sess0) = session else {
            fail(&tx);
            return;
        };
        let mut sess = renew_if_stale(&sess0).unwrap_or_else(|_| sess0.clone());
        if sess.directory_token != sess0.directory_token {
            let _ = tx.send(MediaMsg::Session(Box::new(sess.clone())));
        }
        let fetch = |sess: &Session| {
            if let Some(oid) = url.strip_prefix("photo:") {
                client::fetch_profile_photo(sess, oid)
            } else {
                client::fetch_group_photo(sess, url.strip_prefix("groupphoto:").unwrap_or(""))
            }
        };
        match fetch(&sess) {
            Ok(bytes) => {
                let _ = cache.save_image(&url, &bytes);
                media_send_ready(&tx, &url, &bytes);
            }
            Err(e) if e.contains("401") || e.contains("403") => {
                if let Ok(r) = renew_if_stale(&sess) {
                    let _ = tx.send(MediaMsg::Session(Box::new(r.clone())));
                    sess = r;
                } else if let Ok(r) = client::renew_session(&sess) {
                    let _ = keychain::save_session(&r);
                    let _ = tx.send(MediaMsg::Session(Box::new(r.clone())));
                    sess = r;
                }
                match fetch(&sess) {
                    Ok(bytes) => {
                        let _ = cache.save_image(&url, &bytes);
                        media_send_ready(&tx, &url, &bytes);
                    }
                    Err(_) => fail(&tx),
                }
            }
            Err(_) => fail(&tx),
        }
        return;
    }
    let Some(mut sess) = session else {
        fail(&tx);
        return;
    };
    match renew_if_stale(&sess) {
        Ok(r) => {
            if r.directory_token != sess.directory_token {
                let _ = tx.send(MediaMsg::Session(Box::new(r.clone())));
            }
            sess = r;
        }
        Err(_) => {
            fail(&tx);
            return;
        }
    }
    let Some(cred1) = media_credential(&cred, &sess) else {
        fail(&tx);
        return;
    };
    match client::fetch_image(&url, &cred1) {
        Ok(bytes) => {
            let _ = cache.save_image(&url, &bytes);
            media_send_ready(&tx, &url, &bytes);
        }
        Err(e) if e.contains("401") => {
            if let Ok(mut g) = cred.lock() {
                *g = None;
            }
            if let Ok(r) = client::renew_session(&sess) {
                let _ = keychain::save_session(&r);
                let _ = tx.send(MediaMsg::Session(Box::new(r.clone())));
                sess = r;
            }
            let Some(cred2) = media_credential(&cred, &sess) else {
                fail(&tx);
                return;
            };
            match client::fetch_image(&url, &cred2) {
                Ok(bytes) => {
                    let _ = cache.save_image(&url, &bytes);
                    media_send_ready(&tx, &url, &bytes);
                }
                Err(_) => fail(&tx),
            }
        }
        Err(_) => fail(&tx),
    }
}

fn spawn_image_workers(s: &mut State) {
    while s.image_inflight < 4 {
        let Some(url) = s.image_queue.pop_front() else { break };
        s.image_inflight += 1;
        let tx = s.media_tx.clone();
        let cache = s.cache.clone();
        let cred = s.skype_cred.clone();
        let session = s.session.clone();
        std::thread::spawn(move || media_worker(url, cache, cred, session, tx));
    }
}

fn toggle_notifications(s: &mut State) {
    s.notifications_enabled = !s.notifications_enabled;
    if s.notifications_enabled {
        notify::request_authorization();
    }
}

fn update_notifications(s: &mut State) {
    if s.secondary {
        return;
    }
    let total: u32 = s.chats.iter().filter(|c| !c.muted).map(|c| c.unread_count).sum();
    let label = if total == 0 { None } else { Some(total.to_string()) };
    if s.badge_value != label {
        notify::set_badge(label.as_deref());
        s.badge_value = label;
    }
    let was_seeded = s.notif_seeded;
    let mut posts: Vec<(String, String, String)> = Vec::new();
    for chat in s.chats.clone() {
        if chat.last_id.is_empty() {
            continue;
        }
        let known = s.notif_seen.contains_key(&chat.id);
        let entry = s.notif_seen.entry(chat.id.clone()).or_insert_with(|| (String::new(), 0));
        let arrival = client::arrival_ms(&chat.ts).unwrap_or(0) as i64;
        let is_new = if !chat.last_id.is_empty() && chat.last_id.bytes().all(|b| b.is_ascii_digit()) {
            let id = chat.last_id.trim_start_matches('0');
            let id = if id.is_empty() { "0" } else { id };
            if !entry.0.is_empty() && (id.len() < entry.0.len() || (id.len() == entry.0.len() && id <= entry.0.as_str())) {
                false
            } else if entry.1 > 0 && arrival > 0 && arrival < entry.1 {
                false
            } else {
                entry.0 = id.to_string();
                if arrival > 0 {
                    entry.1 = arrival;
                }
                true
            }
        } else if entry.0 == chat.last_id {
            false
        } else if entry.1 > 0 && arrival > 0 && arrival < entry.1 {
            false
        } else {
            entry.0 = chat.last_id.clone();
            if arrival > 0 {
                entry.1 = arrival;
            }
            true
        };
        if !is_new {
            continue;
        }
        let own = chat.last_sender.eq_ignore_ascii_case(&s.own_id)
            || chat.last_sender.eq_ignore_ascii_case(&format!("8:orgid:{}", s.own_id))
            || chat.last_sender.to_lowercase().ends_with(&format!("/8:orgid:{}", s.own_id.to_lowercase()));
        let fresh = known || arrival > s.notif_seeded_at_ms;
        if was_seeded && fresh && chat.unread && !chat.muted && !own && !chat.last_sender.is_empty() {
            posts.push((chat.id.clone(), chat.title.clone(), chat.last_id.clone()));
        }
    }
    if !was_seeded {
        s.notif_seeded_at_ms = now_epoch_secs() * 1000;
        s.notif_seeded = true;
    }
    if s.notifications_enabled {
        let scope = s
            .session
            .as_ref()
            .map(|x| format!("{}:{}", x.tenant_id, x.account_id))
            .unwrap_or_default();
        let mut iter = posts.iter();
        for (chat_id, title, msg_id) in iter.by_ref().take(5) {
            let ident = cache::digest_of(&[&scope, chat_id, msg_id]);
            notify::post(title, "New message in Teams", chat_id, &ident);
        }
        let rest = iter.count();
        if rest > 0 {
            let ident = cache::digest_of(&[&scope, "summary", &s.notif_seeded_at_ms.to_string()]);
            notify::post("Teams", &format!("{rest} more new messages"), "", &ident);
        }
    }
}

fn write_worker(action: WriteAction, session: Session, tx: Sender<WriteMsg>) {
    let tag = action.tag();
    let fail = |tx: &Sender<WriteMsg>, e: String| {
        let _ = tx.send(WriteMsg::Failed(e));
    };
    let run = |sess: &Session, action: &WriteAction| -> Result<(), String> {
        match action {
            WriteAction::Send { chat_id, text, reply } => client::send_message(sess, chat_id, text, reply.as_ref()).map(|_| ()),
            WriteAction::React { chat_id, message_id, key } => client::set_reaction(sess, chat_id, message_id, key),
            WriteAction::Edit { chat_id, message, text } => client::edit_message(sess, chat_id, message, text),
            WriteAction::Delete { chat_id, message_id } => client::delete_message(sess, chat_id, message_id),
            WriteAction::MarkRead { chat_id, message } => {
                client::HttpTeamsRead::new(sess.clone()).mark_read(chat_id, message)
            }
        }
    };
    let Ok(mut sess) = renew_if_stale(&session) else {
        fail(&tx, "Session renewal failed".to_string());
        return;
    };
    if sess.messaging_token != session.messaging_token {
        let _ = tx.send(WriteMsg::Session(Box::new(sess.clone())));
    }
    match run(&sess, &action) {
        Ok(()) => {
            let _ = tx.send(WriteMsg::Done(tag));
        }
        Err(e) if e.contains("401") || e.contains("403") => {
            match client::renew_session(&sess) {
                Ok(r) => {
                    let _ = keychain::save_session(&r);
                    let _ = tx.send(WriteMsg::Session(Box::new(r.clone())));
                    sess = r;
                    match run(&sess, &action) {
                        Ok(()) => {
                            let _ = tx.send(WriteMsg::Done(tag));
                        }
                        Err(e2) => fail(&tx, format!("{e}; retry: {e2}")),
                    }
                }
                Err(re) => fail(&tx, format!("{e}; renewal: {re}")),
            }
        }
        Err(e) => fail(&tx, e),
    }
}

fn spawn_write(s: &mut State, action: WriteAction) {
    if s.write_inflight {
        return;
    }
    let Some(session) = s.session.clone() else {
        s.status = "Not signed in.".to_string();
        return;
    };
    s.write_inflight = true;
    let tx = s.write_tx.clone();
    std::thread::spawn(move || write_worker(action, session, tx));
}

fn submit_composer(s: &mut State) {
    if s.write_inflight {
        return;
    }
    let text = s.composer_edit.text.trim().to_string();
    if text.is_empty() {
        return;
    }
    if text.len() > 28_000 {
        s.status = "Message too long.".to_string();
        return;
    }
    let Some(chat_id) = s.selected.clone() else { return };
    if let Some(mid) = s.editing_id.clone() {
        let Some(msg) = s
            .messages
            .get(&chat_id)
            .and_then(|ms| ms.iter().find(|m| m.id == mid).cloned())
        else {
            return;
        };
        spawn_write(s, WriteAction::Edit { chat_id, message: msg, text });
    } else {
        let reply = s.replying_to.as_ref().map(|m| client::ReplyQuote {
            message_id: m.id.clone(),
            sender_id: m.sender_id.clone(),
            sender_name: m.sender_name.clone(),
            arrival_ms: client::arrival_ms(&m.arrival).unwrap_or(0) as i64,
            preview: html::one_line(&html::plain_text(&m.html)),
        });
        spawn_write(s, WriteAction::Send { chat_id, text, reply });
    }
}

fn avatar_fingerprint(state: &State) -> u64 {
    let mut hash: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut mix = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(state.own_id.as_bytes());
    mix(state.own_name.as_bytes());
    if let Some(selected) = &state.selected {
        mix(selected.as_bytes());
        if let Some(msgs) = state.messages.get(selected) {
            for message in msgs {
                mix(message.sender_id.as_bytes());
                mix(message.sender_name.as_bytes());
            }
        }
    }
    for chat in &state.chats {
        mix(chat.id.as_bytes());
        for person in &chat.members {
            mix(person.id.as_bytes());
            mix(person.name.as_bytes());
        }
    }
    hash
}

fn scan_fingerprint(state: &State) -> Option<(String, u64)> {
    let selected = state.selected.as_ref()?;
    let messages = state.messages.get(selected)?;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(selected.as_bytes());
    mix(&(messages.len() as u64).to_le_bytes());
    for message in messages {
        mix(message.id.as_bytes());
        let html = message.html.as_bytes();
        mix(&html[..32.min(html.len())]);
        mix(&html[html.len().saturating_sub(32)..]);
        mix(&(message.reactions.len() as u64).to_le_bytes());
        for reaction in &message.reactions {
            mix(reaction.key.as_bytes());
            mix(&(reaction.count as u64).to_le_bytes());
        }
    }
    Some((selected.clone(), hash))
}

fn poll(s: &mut State, _dt: f64, tx: &mut rune::Tx) -> bool {
    let mut changed = false;

    if s.viewing.is_some() {
        changed |= s.zoom.poll(tx.clock(), tx);
    }

    if s.screen == Screen::SignIn && s.session.is_none() {
        signin::ensure_attached(&s.slot);
        if let Some(session) = signin::poll_scrape(&s.slot) {
            apply_signin(s, session);
            changed = true;
        } else if !s.signin_timed_out && s.signin_started_at.elapsed() >= Duration::from_secs(300) {
            s.signin_timed_out = true;
            s.status = "Sign-in timed out. Retry to load the Microsoft sign-in page again.".to_string();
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
                s.hidden_until_reply.retain(|id, ts| {
                    s.chats
                        .iter()
                        .find(|c| &c.id == id)
                        .map(|c| &c.ts == ts)
                        .unwrap_or(false)
                });
                merge_teams(s);
                update_notifications(s);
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
                if s.screen == Screen::SignIn {
                    s.screen = Screen::Main;
                }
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

    loop {
        match s.media_rx.try_recv() {
            Ok(MediaMsg::Ready { url, width, height, rgba }) => {
                if s.images.len() >= 512 {
                    s.images.retain(|held, _| {
                        held.contains("/personal-expressions/")
                            || held.starts_with("photo:")
                            || held.starts_with("groupphoto:")
                    });
                }
                let px = Pixels::new();
                px.set(width, height, rgba);
                s.images.insert(url.clone(), px);
                s.image_pending.remove(&url);
                s.image_inflight = s.image_inflight.saturating_sub(1);
                changed = true;
            }
            Ok(MediaMsg::Failed { url }) => {
                s.image_failed.insert(url.clone());
                s.image_pending.remove(&url);
                s.image_inflight = s.image_inflight.saturating_sub(1);
                changed = true;
            }
            Ok(MediaMsg::Session(sess)) => {
                if let Some(cur) = &mut s.session {
                    *cur = *sess;
                }
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    if s.screen == Screen::Main {
        let mut urls: Vec<String> = Vec::new();
        let scan = scan_fingerprint(s);
        if scan != s.scan_key {
            let previous_chat = s.scan_key.as_ref().map(|(chat, _)| chat.clone());
            if previous_chat != scan.as_ref().map(|(chat, _)| chat.clone()) {
                s.parsed.clear();
            }
            s.scan_key = scan;
            let mut fresh: Vec<(String, ParsedMessage)> = Vec::new();
            if let Some(sel) = s.selected.clone() {
                if let Some(msgs) = s.messages.get(&sel) {
                    for m in msgs {
                        match s.parsed.get(&m.id) {
                            Some(hit) if hit.html == m.html => {}
                            _ => fresh.push((m.id.clone(), parse_message(m))),
                        }
                    }
                }
            }
            for (id, entry) in fresh {
                s.parsed.insert(id, entry);
            }
            if let Some(sel) = s.selected.clone() {
                if let Some(msgs) = s.messages.get(&sel) {
                    for m in msgs {
                        if let Some(parsed) = s.parsed.get(&m.id) {
                            for chunk in &parsed.chunks {
                                if let Chunk::Image(url) = chunk {
                                    urls.push(url.clone());
                                }
                            }
                            for (_name, url) in &parsed.emojis {
                                urls.push(url.clone());
                            }
                        }
                        for r in &m.reactions {
                            if emoji::is_pack_key(&r.key) {
                                urls.push(emoji::cdn_url(&r.key));
                            }
                        }
                    }
                }
            }
        }
        if s.emoji_open {
            for (key, _) in emoji::PICKER {
                urls.push(emoji::cdn_url(key));
            }
        }
        let avatar_fp = avatar_fingerprint(s);
        if s.avatar_scan != Some(avatar_fp) {
            s.avatar_scan = Some(avatar_fp);
            for chat in &s.chats {
                if let Some(key) = chat_avatar_key(chat, &s.own_id, &s.own_name) {
                    urls.push(key);
                }
            }
            if let Some(sel) = s.selected.clone() {
                if let Some(msgs) = s.messages.get(&sel) {
                    for message in msgs {
                        if let Some(key) = person_photo_key(&message.sender_id) {
                            urls.push(key);
                        }
                    }
                }
                if let Some(chat) = s.chats.iter().find(|c| c.id == sel) {
                    for person in &chat.members {
                        if let Some(key) = person_photo_key(&person.id) {
                            urls.push(key);
                        }
                    }
                }
            }
        }
        for url in urls {
            if !s.images.contains_key(&url) && !s.image_pending.contains(&url) && !s.image_failed.contains(&url) {
                s.image_pending.insert(url.clone());
                s.image_queue.push_back(url);
            }
        }
        spawn_image_workers(s);
    }
    loop {
        match s.shared_rx.try_recv() {
            Ok(SharedMsg::Loaded { chat_id, items }) => {
                s.shared.insert(chat_id.clone(), items);
                s.shared_loading.remove(&chat_id);
                changed = true;
            }
            Ok(SharedMsg::Failed { chat_id }) => {
                s.shared_failed.insert(chat_id.clone());
                s.shared_loading.remove(&chat_id);
                changed = true;
            }
            Ok(SharedMsg::Session(sess)) => {
                if let Some(cur) = &mut s.session {
                    *cur = *sess;
                }
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    if s.screen == Screen::Main && s.session.is_some() {
        if let Some(sel) = s.selected.clone() {
            if !s.shared.contains_key(&sel) && !s.shared_loading.contains(&sel) && !s.shared_failed.contains(&sel) {
                s.shared_loading.insert(sel.clone());
                let tx = s.shared_tx.clone();
                let session = s.session.clone();
                std::thread::spawn(move || shared_worker(sel, session, tx));
            }
        }
    }
    loop {
        match s.hierarchy_rx.try_recv() {
            Ok(HierarchyMsg::Loaded(teams)) => {
                s.teams = teams;
                merge_teams(s);
                changed = true;
            }
            Ok(HierarchyMsg::Failed) => {}
            Ok(HierarchyMsg::Session(sess)) => {
                if let Some(cur) = &mut s.session {
                    *cur = *sess;
                }
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    if s.session.is_some() && !s.hierarchy_started {
        s.hierarchy_started = true;
        let tx = s.hierarchy_tx.clone();
        let session = s.session.clone();
        std::thread::spawn(move || hierarchy_worker(session, tx));
    }

    if s.session.is_some() && !s.fetching && (s.needs_fetch || Instant::now() >= s.next_fetch_at) {
        spawn_fetch(s);
    }

    loop {
        match s.write_rx.try_recv() {
            Ok(WriteMsg::Done(tag)) => {
                s.write_inflight = false;
                if matches!(tag, WriteTag::Send | WriteTag::Edit) {
                    s.composer_edit = TextEdit::new("");
                    s.editing_id = None;
                    s.replying_to = None;
                    s.status = "Sent.".to_string();
                }
                s.needs_fetch = true;
                changed = true;
                drain_mark_read_queue(s);
            }
            Ok(WriteMsg::Failed(e)) => {
                s.write_inflight = false;
                s.status = e;
                changed = true;
                drain_mark_read_queue(s);
            }
            Ok(WriteMsg::Session(sess)) => {
                if let Some(cur) = &mut s.session {
                    *cur = *sess;
                }
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    loop {
        match s.search_rx.try_recv() {
            Ok(SearchMsg::Loaded { query, hits }) => {
                if query == s.server_query_done {
                    s.server_hits = hits;
                    s.server_error.clear();
                }
                s.server_loading = false;
                changed = true;
            }
            Ok(SearchMsg::Failed { query, error }) => {
                if query == s.server_query_done {
                    s.server_error = error;
                }
                s.server_loading = false;
                changed = true;
            }
            Ok(SearchMsg::Session(sess)) => {
                if let Some(cur) = &mut s.session {
                    *cur = *sess;
                }
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    {
        let q = s.inspect_edit.text.trim().to_string();
        if q != s.search_last_text {
            s.search_last_text = q.clone();
            s.search_changed_at = Instant::now();
        }
        if s.tab == InspectorTab::Search
            && s.search_server
            && q.chars().count() >= 3
            && !s.server_loading
            && q != s.server_query_done
            && s.search_changed_at.elapsed() >= Duration::from_millis(700)
        {
            s.server_loading = true;
            s.server_error.clear();
            s.server_query_done = q.clone();
            let tx = s.search_tx.clone();
            let session = s.session.clone();
            std::thread::spawn(move || search_worker(q, session, tx));
            changed = true;
        }
    }

    let cur_prefs = current_prefs(s);
    if cur_prefs != s.prefs_saved {
        let _ = s.cache.save_prefs(&cur_prefs);
        s.prefs_saved = cur_prefs;
    }

    changed
}

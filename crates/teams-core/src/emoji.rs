use std::collections::HashMap;
use std::sync::LazyLock;

pub const FLUENT: &str = "https://raw.githubusercontent.com/microsoft/fluentui-emoji/1ffb34c752ecf5d402f04cfb4b392c77f57c54bc/";

type Entry = (&'static str, &'static str, &'static str, &'static str);

static FLUENT_ROWS: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    include_str!("fluent.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some((fields.next()?, fields.next()?, fields.next()?, fields.next()?))
        })
        .collect()
});

static CATALOG: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let mut rows: Vec<Entry> = PICKER.iter().map(|&(k, g)| (k, g, k, "-")).collect();
    for &(key, glyph, label, path) in FLUENT_ROWS.iter() {
        if let Some(index) = PICKER.iter().position(|&(k, _)| k == key) {
            rows[index].2 = label;
        } else {
            rows.push((key, glyph, label, path));
        }
    }
    rows
});

static BY_KEY: LazyLock<HashMap<&str, Entry>> = LazyLock::new(|| CATALOG.iter().map(|&v| (v.0, v)).collect());
const REACTION_ART: &[&str] = &["like", "sarcastic"];
static BY_FIRST: LazyLock<HashMap<char, Vec<Entry>>> = LazyLock::new(|| {
    let mut map = HashMap::<char, Vec<Entry>>::new();
    for &entry in CATALOG.iter() {
        if REACTION_ART.contains(&entry.0) { continue; }
        if let Some(c) = entry.1.chars().next() { map.entry(c).or_default().push(entry); }
    }
    for &entry in FLUENT_ROWS.iter() {
        if REACTION_ART.contains(&entry.0) || !PICKER.iter().any(|&(k, _)| k == entry.0) { continue; }
        if let Some(c) = entry.1.chars().next() { map.entry(c).or_default().push(entry); }
    }
    for entries in map.values_mut() {
        entries.sort_by_key(|e| std::cmp::Reverse(e.1.len()));
        entries.dedup_by_key(|e| e.1);
    }
    map
});

pub fn search(filter: &str) -> Vec<(&'static str, &'static str)> {
    let mut hits: Vec<(u8, usize, usize, &'static str, &'static str)> = CATALOG.iter().enumerate().filter_map(|(index, &(key, glyph, label, _))| {
        if REACTION_ART.contains(&key) { return None; }
        let rank = if key == filter || label == filter { 0 }
            else if key.starts_with(filter) { 1 }
            else if label.starts_with(filter) { 2 }
            else if key.contains(filter) { 3 }
            else if label.contains(filter) { 4 }
            else { return None };
        Some((rank, label.len(), index, key, glyph))
    }).collect();
    hits.sort_by_key(|&(rank, len, index, _, _)| (rank, len, index));
    hits.into_iter().map(|(_, _, _, key, glyph)| (key, glyph)).collect()
}

pub fn artwork(key: &str) -> Option<String> {
    let path = BY_KEY.get(key)?.3;
    Some(if path == "-" { cdn_url(key) } else { format!("{FLUENT}{path}") })
}

pub fn glyph_of(key: &str) -> Option<&'static str> {
    BY_KEY.get(key).map(|entry| entry.1)
}

pub fn label_of(key: &str) -> Option<&'static str> {
    BY_KEY.get(key).map(|entry| entry.2)
}

pub struct Art {
    pub url: String,
    pub glyph: Option<&'static str>,
    pub label: Option<&'static str>,
}

pub fn resolve(key: &str) -> Art {
    Art {
        url: artwork(key).unwrap_or_else(|| cdn_url(key)),
        glyph: glyph_of(key),
        label: label_of(key),
    }
}

pub fn fluent_asset(url: &str) -> bool {
    url.strip_prefix(FLUENT).is_some_and(|path| path.starts_with("assets/") && CATALOG.iter().any(|e| e.3 == path))
}

pub const CDN_BASE: &str =
    "https://statics.teams.cdn.office.net/evergreen-assets/personal-expressions/v2/assets/emoticons";

pub fn is_pack_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
}

pub fn cdn_url(key: &str) -> String {
    format!("{CDN_BASE}/{key}/default/40_f.png")
}

pub fn map_prose(text: &str, mut render: impl FnMut(&str, &str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, part) in text.split('`').enumerate() {
        if i > 0 { out.push('`'); }
        for word in part.split_inclusive(char::is_whitespace) {
            if i % 2 != 0 || word.is_ascii() || word.contains("://") || word.contains("](")
            {
                out.push_str(word);
                continue;
            }
            let mut rest = word;
            while !rest.is_empty() {
                let c = rest.chars().next().unwrap();
                if let Some(&(key, glyph, _, _)) = BY_FIRST.get(&c).and_then(|items| items.iter().find(|e| rest.starts_with(e.1)))
                    && !rest[glyph.len()..].starts_with(['\u{200d}', '\u{1f3fb}', '\u{1f3fc}', '\u{1f3fd}', '\u{1f3fe}', '\u{1f3ff}'])
                {
                    out.push_str(&render(key, glyph));
                    rest = &rest[glyph.len()..];
                } else {
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
    }
    out
}

pub fn url_key(url: &str) -> Option<String> {
    let at = url.find("/emoticons/")?;
    let rest = &url[at + "/emoticons/".len()..];
    let key = rest.split('/').next()?;
    is_pack_key(key).then(|| key.to_string())
}

pub fn custom_name(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in url.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("x{hash:016x}")
}

pub const PICKER: &[(&str, &str)] = &[("1f603_grinningfacewithbigeyes", "😃"), ("grinningfacewithsmilingeyes", "😄"), ("1f601_beamingfacewithsmilingeyes", "😁"), ("laugh", "😆"), ("sweatgrinning", "😅"), ("rofl", "🤣"), ("cwl", "😂"), ("smile", "🙂"), ("upsidedownface", "🙃"), ("meltingface", "🫠"), ("wink", "😉"), ("smileeyes", "😊"), ("angel", "😇"), ("inlove", "🥰"), ("hearteyes", "😍"), ("stareyes", "🤩"), ("1f618_facethrowingakiss", "😘"), ("kiss", "😗"), ("tongueout", "😋"), ("1f61b_facewithtongue", "😛"), ("winktongueout", "😜"), ("1f92a_zanyface", "🤪"), ("squintingfacewithtongue", "😝"), ("1f911_moneymouthface", "🤑"), ("1f917_huggingface", "🤗"), ("giggle", "🤭"), ("lipssealed", "🤫"), ("think", "🤔"), ("wonder", "🤨"), ("speechless", "😐"), ("expressionless", "😑"), ("blankface", "😶"), ("smirk", "😏"), ("unamused", "😒"), ("dull", "🙄"), ("1f62c_grimacingface", "😬"), ("pensive", "😔"), ("sleepy", "😪"), ("sleepingface", "😴"), ("1f637_facewithmedicalmask", "😷"), ("ill", "🤒"), ("1f915_facewithheadbandage", "🤕"), ("1f922_nauseatedface", "🤢"), ("1f927_sneezingface", "🤧"), ("1f975_hotface", "🥵"), ("shivering", "🥶"), ("1f974_woozyface", "🥴"), ("1f635_dizzyface", "😵"), ("1f92f_explodinghead", "🤯"), ("1f920_facewithcowboyhat", "🤠"), ("party", "🥳"), ("cool", "😎"), ("nerdy", "🤓"), ("1f9d0_facewithmonocle", "🧐"), ("hi", "👋"), ("1f91a_raisedbackofhand", "🤚"), ("1f590_handwithfingerssplayed", "🖐️"), ("highfive", "✋"), ("vulcansalute", "🖖"), ("1f90f_pinchinghand", "🤏"), ("pinchedfingers", "🤌"), ("fingerheart", "🫰"), ("1f91f_loveyougesture", "🤟"), ("rock", "🤘"), ("call", "🤙"), ("pointleftindex", "👈"), ("pointrightindex", "👉"), ("1f446_backhandindexpointingup", "👆"), ("pointdownindex", "👇"), ("pointupindex", "☝️"), ("like", "👍"), ("no", "👎"), ("raisedfist", "✊"), ("1f44a_oncomingfist", "👊"), ("sarcastic", "👏"), ("thewave1", "🙌"), ("1f932_palmsuptogether", "🤲"), ("handshake", "🤝"), ("praying", "🙏"), ("muscle", "💪"), ("heart", "❤️"), ("heartorange", "🧡"), ("heartyellow", "💛"), ("heartgreen", "💚"), ("heartblue", "💙"), ("heartpurple", "💜"), ("heartblack", "🖤"), ("heartwhite", "🤍"), ("heartbrown", "🤎"), ("brokenheart", "💔"), ("twohearts", "💕"), ("1f493_beatingheart", "💓"), ("growingheart", "💗"), ("sparklingheart", "💖"), ("1f4af_hundredpointssymbol", "💯"), ("fire", "🔥"), ("star", "⭐"), ("2728_sparkles", "✨"), ("1f4a5_collisionsymbol", "💥"), ("1f389_partypopper", "🎉"), ("1f38a_confettiball", "🎊"), ("2705_whiteheavycheckmark", "✅"), ("274c_crossmark", "❌"), ("2753_blackquestionmarkornament", "❓"), ("2757_heavyexclamationmarksymbol", "❗"), ("idea", "💡"), ("1f4b0_moneybag", "💰"), ("1f4cc_pushpin", "📌"), ("1f4ce_paperclip", "📎"), ("2702_blackscissors", "✂️"), ("1f512_locked", "🔒"), ("1f511_key", "🔑"), ("bomb", "💣"), ("1f440_eyes", "👀"), ("1f464_bustinsilhouette", "👤"), ("1f465_bustsinsilhouette", "👥")];

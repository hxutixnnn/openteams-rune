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

//! Memoized composer toolbar rows (`composer-toolbar-items` and `composer-toolbar-trailing`) and
//! narrow fold layout.
//!
//! Cached in their own `rune::region_with` regions so plain typing (characters 2..N, backspace,
//! cursor moves, multiline auto-grow) hits cache and reuses the flattened toolbar slices without
//! re-cloning model selections, re-measuring labels via `narrow::text_w`, or rebuilding pickers.

use opencode_i18n::t;

use super::super::narrow::{self, Agent};
use super::super::*;
use super::picker_trigger;
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;

fn emoji_query(s: &App) -> Option<(usize, usize, String)> {
    let (start, end) = s.composer.range();
    if start != end || s.composer.is_composing() { return None; }
    let before = s.composer.text.get(..end)?;
    if before.matches('`').count() % 2 != 0 { return None; }
    teams_core::typing::active_query(before, end)
}

fn emoji_items(s: &App, p: &Pal) -> Vec<El> {
    let Some((_, _, query)) = emoji_query(s) else {
        return vec![row().key("teams-emoji").role("button").label(t!("rune.teams.searchEmoji")).help(t!("rune.teams.typeToSearchEmoji"))
            .size(28.0, 28.0).radius(6.0).hover(p.hover).center().child(crate::teams::pack_face(s, "smile", 21.0, p))
            .on_press(|s: &mut App, tx: &mut rune::Tx| {
                let start = s.composer.range().0;
                let space = s.composer.text[..start].chars().next_back().is_some_and(|c| !c.is_whitespace());
                s.composer.insert(if space { " :" } else { ":" });
                s.composer.focused = true;
                s.composer_on_change(tx);
            })];
    };
    let filter = query.to_ascii_lowercase();
    let hits = teams_core::recent_emoji::rank(crate::teams::recent_emoji(s), teams_core::emoji::search(&filter));
    let limit = if s.narrow() { 4 } else { 8 };
    let pages = hits.len().div_ceil(limit).max(1);
    let page = crate::teams::emoji_page(s, &filter).min(pages - 1);
    let start = page * limit;
    let mut items: Vec<El> = hits[start..hits.len().min(start + limit)].iter().map(|&(key, glyph)| {
        let face = crate::teams::pack_face(s, key, 21.0, p);
        row().key(format!("emoji-{key}")).role("button").label(key).help(key).center().size(28.0, 28.0)
            .radius(6.0).hover(p.hover).child(face).on_press(move |s: &mut App, tx: &mut rune::Tx| {
                let Some((from, to, _)) = emoji_query(s) else { return };
                s.composer.set_selection(from, to);
                s.composer.insert(glyph);
                s.composer.focused = true;
                crate::teams::touch_recent_emoji(s, key);
                s.composer_on_change(tx);
            })
    }).collect();
    let custom = crate::teams::custom_emoji::matches(s, &filter);
    let custom_limit = if s.narrow() { 2 } else { 4 };
    for item in custom.into_iter().take(custom_limit) {
        let name = item.display_name.clone();
        let face = crate::teams::custom_emoji::face(s, p, &name, 21.0).unwrap_or_else(|| text(name.clone()).color(p.muted));
        items.push(
            row().key(format!("emoji-custom-{name}")).role("button").label(name.clone())
                .help(format!("Send :{name}: as an image")).center().size(28.0, 28.0).radius(6.0).hover(p.hover)
                .child(face).on_press(move |s: &mut App, tx: &mut rune::Tx| {
                    let Some((from, to, _)) = emoji_query(s) else { return };
                    s.composer.set_selection(from, to);
                    s.composer.insert("");
                    s.composer.focused = true;
                    if crate::teams::custom_emoji::send_as_image(s, &name) {
                        s.composer_on_change(tx);
                    }
                }),
        );
    }
    if pages > 1 {
        let filter = filter.clone();
        items.push(row().key("emoji-more").role("button").label(format!("more emoji {}/{}", page + 1, pages))
            .help("Show more emoji results").center().size(28.0, 28.0).radius(6.0).hover(p.hover)
            .child(text("›").color(p.muted)).on_press(move |s: &mut App, _tx: &mut rune::Tx| {
                crate::teams::emoji_turn_page(s, &filter, pages);
            }));
    }
    items
}

/// The leading items and spacer (`room`) before the trailing cluster in the bar under the editor,
/// cached inside its own `region_with`.
pub(super) fn items(s: &App, p: &Pal, scope: &str, queues: bool) -> Vec<El> {
    let editing_ready = s.queue_editing().is_some() && session_view::composer::ready(s);
    let selected = s.selection();
    let presets = s.picker_model_presets();
    let badge_stamp = (!presets)
        .then(|| super::model_badge_stamp_for(s, &selected.model.provider, &selected.model.id))
        .flatten();
    let key = super::super::header::scoped(scope, "composer-toolbar-items");
    #[cfg(not(target_arch = "wasm32"))]
    let gif = crate::teams::enabled() && crate::teams::gif::available(s);
    #[cfg(target_arch = "wasm32")]
    let gif = false;
    let inputs = (
        (p.theme, p.generation, p.dark, p.forced, p.readable, opencode_ui::readability::stamp()),
        opencode_i18n::locale().id(),
        session_view::style::dock_w().to_bits(),
        session_view::scroller::device_scale().to_bits(),
        session_view::style::hover_none(),
        (s.narrow(), s.layout.narrow.sm()),
        crate::keymap::overrides::version(),
        crate::speech::listening(s),
        (queues, editing_ready, gif, crate::teams::enabled().then(|| {
            let query = emoji_query(s);
            let page = query.as_ref().map_or(0, |(_, _, q)| crate::teams::emoji_page(s, &q.to_ascii_lowercase()));
            (query, s.media_store().markdown.version(), page, crate::teams::recent_emoji(s))
        })),
        (&selected.model, &selected.agent, s.picker_show_agent(), presets, badge_stamp),
    );
    vec![rune::region_with(key.clone(), inputs, || {
        row()
            .key(key)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(28.0)
            .gap(2.0)
            .center_y()
            .children(items_inner(s, p, scope, queues, editing_ready, &selected, presets, badge_stamp))
    })]
}

/// Trailing toolbar controls placed immediately before `submit-slot` (`exit-shell` and the
/// dictation mic), cached in their own `region_with` and grouped inside `toolbar-trailing` so
/// wide-to-dock launches glide them together with `submit-slot` along the shrinking right edge.
pub(super) fn trailing(s: &App, p: &Pal, scope: &str) -> Vec<El> {
    let selected = s.selection();
    let presets = s.picker_model_presets();
    let badge_stamp = (!presets)
        .then(|| super::model_badge_stamp_for(s, &selected.model.provider, &selected.model.id))
        .flatten();
    let key = super::super::header::scoped(scope, "composer-toolbar-trailing");
    let inputs = (
        (p.theme, p.generation, p.dark, p.forced, p.readable, opencode_ui::readability::stamp()),
        opencode_i18n::locale().id(),
        session_view::style::dock_w().to_bits(),
        session_view::scroller::device_scale().to_bits(),
        session_view::style::hover_none(),
        (s.narrow(), s.layout.narrow.sm()),
        crate::keymap::overrides::version(),
        crate::speech::listening(s),
        (&selected.model, &selected.agent, s.picker_show_agent(), presets, badge_stamp),
    );
    vec![rune::region_with(key.clone(), inputs, || {
        row()
            .key(key)
            .h(28.0)
            .center_y()
            .shrink()
            .children(trailing_inner(s, p, scope, &selected, presets, badge_stamp))
    })]
}

fn resolve_badge(
    s: &App,
    model: &opencode_kit::model::ModelRef,
    badge_stamp: Option<(bool, Option<u64>)>,
) -> Option<(String, bool)> {
    match badge_stamp {
        Some((true, _)) => Some((t!("model.tag.free").into(), false)),
        Some((false, Some(_))) => super::super::header::plugins::with_colon_key(&model.provider, &model.id, |key| {
            session_view::pickers::view::model_trigger_badge(s, key)
        }),
        _ => None,
    }
}

/// Builds the leading toolbar items and `room` spacer. In a narrow window its pickers fold, a step
/// at a time (`narrow::Toolbar`), so Send never clips (p263).
#[allow(clippy::too_many_arguments)]
fn items_inner(
    s: &App,
    p: &Pal,
    scope: &str,
    queues: bool,
    editing_ready: bool,
    selected: &crate::pickers::Selection,
    presets: bool,
    badge_stamp: Option<(bool, Option<u64>)>,
) -> Vec<El> {
    let model = &selected.model;
    let effort = if model::is_default_effort(&model.variant) {
        t!("common.default").into()
    } else {
        model::effort_label(&model.variant)
    };
    let agent = s.picker_show_agent().then(|| model::capitalize(&selected.agent));
    let model_name = s.composer_ext.pickers.model_name(model);
    let provider = s.composer_ext.pickers.provider_label(model);
    let model_w = if presets {
        session_view::pickers::presets::view::trigger_label_w(s, |w| narrow::text_w(w, UI))
    } else {
        session_view::pickers::view::model_label_w(&s.diag.knobs, model, provider.as_deref(), &model_name, |w| narrow::text_w(w, UI))
    };
    let has_mic = crate::dictation::toolbar(s, p).is_some();
    let dictating = crate::dictation::is_active(s);
    let default_effort = model.variant.is_empty() || model.variant == "default";
    let badge = resolve_badge(s, model, badge_stamp);
    let badge_text = badge.as_ref().map(|(l, _)| l.as_str());
    let fold_with = |effort: Option<&str>| folds(s, scope, agent.as_deref(), model_w, badge_text, effort, has_mic, dictating);
    let fold = fold_with((!presets && s.has_effort()).then_some(effort.as_str()).filter(|_| !default_effort));
    let effort_shows = !presets && s.has_effort() && fold.effort && (!default_effort || fold_with(Some(effort.as_str())) == fold);
    let agent = agent.and_then(|name| match fold.agent {
        Agent::Name => Some(picker_trigger(s, p, Kind::Agent, &name, p.muted, fold.chevrons)),
        Agent::Icon => Some(agent_icon(s, p, &name)),
        Agent::Gone => None,
    });
    let hidden = |el: El| crate::add_menu::shell_hidden(s, el);
    let teams = crate::teams::enabled();
    let mut out = Vec::new();
    if !teams { out.push(crate::add_menu::trigger(s, p)); }
    if !teams { out.extend(agent.map(hidden)); }
    if teams {
        #[cfg(not(target_arch = "wasm32"))]
        out.push(crate::teams::uploads::button(p));
        out.push(crate::teams::formatting::button(p));
        #[cfg(not(target_arch = "wasm32"))]
        out.extend(crate::teams::delivery_options(s, p));
        #[cfg(not(target_arch = "wasm32"))]
        if crate::teams::gif::available(s) { out.push(crate::teams::gif::button(p)); }
        #[cfg(not(target_arch = "wasm32"))]
        out.push(crate::teams::schedule::button(p));
        out.extend(emoji_items(s, p));
    } else if presets {
        out.push(hidden(session_view::pickers::presets::view::trigger(s, p, fold.chevrons).shrink().min_w(0.0)));
    } else {
        out.push(hidden(
            session_view::pickers::view::model_trigger(
                s,
                p,
                model,
                provider.as_deref(),
                &model_name,
                badge.as_ref().map(|(l, d)| (l.as_str(), *d)),
                fold.chevrons,
            )
            .shrink()
            .min_w(0.0),
        ));
        if effort_shows {
            out.push(hidden(session_view::pickers::view::effort_trigger(s, p, &model.variant, fold.chevrons)));
        }
        if let Some(sp) = session_view::pickers::view::speed_trigger(s, p, fold.chevrons) {
            out.push(hidden(sp));
        }
    }
    let actions = (!s.kernel.slots.get(&crate::add_menu::ADD_MENU).shell())
        .then(|| {
            // An open queued prompt's other delivery steers it, whether or not a turn runs
            // (`editor.tsx:1430-1440`).
            let editing = editing_ready;
            let steer = editing || s.settings.follow_up == crate::settings::FollowUp::Queue;
            let has_queue = !editing && matches!(&*s.route, Route::Session { id, .. } if !crate::queue::rows(s, id).is_empty());
            (queues || editing)
                .then(|| crate::queue::alternate_hint_for_room::<App>(p, "room", s.layout.narrow.sm(), steer, has_queue))
                .flatten()
        })
        .flatten();
    out.push(spacer().key("room").h(28.0).min_w(0.0).justify_end().center_y().children(actions));
    out
}

fn trailing_inner(
    s: &App,
    p: &Pal,
    scope: &str,
    selected: &crate::pickers::Selection,
    presets: bool,
    badge_stamp: Option<(bool, Option<u64>)>,
) -> Vec<El> {
    let shell = s.kernel.slots.get(&crate::add_menu::ADD_MENU).shell();
    let mic = crate::dictation::toolbar(s, p);
    let dictating = crate::dictation::is_active(s);
    let mut out = Vec::new();
    // Shell mode keeps Exit 12 pt before Send (`me-3`: 10 pt + 2 pt toolbar gap), unless a
    // dictation also runs beside it (`editor.tsx:491-528`).
    if shell {
        out.push(crate::add_menu::exit_shell_button(p, s.layout.narrow.sm()).mr(12.0));
    }
    if let Some(m) = mic.filter(|_| !crate::teams::enabled()) {
        let show_mic = dictating || (!shell && fold_for_mic(s, scope, dictating, selected, presets, badge_stamp).mic);
        if show_mic {
            out.push(m.mr(2.0).transition(rune::Transition::none()));
        }
    }
    out
}

fn fold_for_mic(
    s: &App,
    scope: &str,
    dictating: bool,
    selected: &crate::pickers::Selection,
    presets: bool,
    badge_stamp: Option<(bool, Option<u64>)>,
) -> narrow::Toolbar {
    let model = &selected.model;
    let effort = if model::is_default_effort(&model.variant) {
        t!("common.default").into()
    } else {
        model::effort_label(&model.variant)
    };
    let agent = s.picker_show_agent().then(|| model::capitalize(&selected.agent));
    let model_name = s.composer_ext.pickers.model_name(model);
    let provider = s.composer_ext.pickers.provider_label(model);
    let model_w = if presets {
        session_view::pickers::presets::view::trigger_label_w(s, |w| narrow::text_w(w, UI))
    } else {
        session_view::pickers::view::model_label_w(&s.diag.knobs, model, provider.as_deref(), &model_name, |w| narrow::text_w(w, UI))
    };
    let default_effort = model.variant.is_empty() || model.variant == "default";
    let badge = resolve_badge(s, model, badge_stamp);
    let badge_text = badge.as_ref().map(|(l, _)| l.as_str());
    let eff = (!presets && s.has_effort()).then_some(effort.as_str()).filter(|_| !default_effort);
    folds(s, scope, agent.as_deref(), model_w, badge_text, eff, true, dictating)
}

/// How far the toolbar folds to fit the width the composer had at the last layout.
#[allow(clippy::too_many_arguments)]
fn folds(
    s: &App,
    scope: &str,
    agent: Option<&str>,
    // The model's label's `[no_chevron, chevron]` widths (`model_label_w`).
    model_w: [f32; 2],
    badge: Option<&str>,
    effort: Option<&str>,
    mic: bool,
    dictating: bool,
) -> narrow::Toolbar {
    // Pre-measure every toolbar label once so building the 7-entry fold table is pure arithmetic.
    let shell_w = s.kernel.slots.get(&crate::add_menu::ADD_MENU).shell().then(|| {
        // Exit and its keys (from 640 wide), 6 in and 6 apart, and 10 before Send.
        let keys = if s.layout.narrow.sm() { 6.0 + narrow::text_w(t!("common.key.esc"), UI_SMALL) + 8.0 } else { 0.0 };
        narrow::text_w(t!("ui.promptInput.exitShell"), UI_MED) + keys + 12.0 + 10.0
    });
    let agent_w = agent.map(|name| narrow::text_w(name, UI));
    let badge_w = badge.map_or(0.0, |b| 4.0 + 8.0 + narrow::text_w(b, session_view::pickers::view::TRIGGER_BADGE));
    let model_w = model_w.map(|w| w + badge_w);
    let effort_w = effort.map(|e| narrow::text_w(e, UI));
    let picker_chevrons = session_view::pickers::view::caret_for(&s.diag.knobs, Kind::Model, true).takes_room();
    // A ghost button: 11 in, then the chevron 4 after the label and 7 from the end, or 11.
    let chip = |text_w: f32, chevron: bool| 11.0 + text_w + if chevron { 27.0 } else { 11.0 };
    let need = |k: usize| {
        let t = narrow::Toolbar::after(k);
        let picker_chev = t.chevrons && picker_chevrons;
        // The add button and its 2 pt margin, the room, and Send.
        let (mut sum, mut count) = (30.0 + 0.0 + 28.0_f32, 3usize);
        let mut push = |w: f32| {
            sum += w;
            count += 1;
        };
        if let Some(w) = shell_w {
            push(w);
        }
        if mic && (t.mic || dictating) {
            push(28.0);
        }
        match (agent_w, t.agent) {
            (Some(w), Agent::Name) => push(chip(w, picker_chev)),
            (Some(_), Agent::Icon) => push(28.0),
            _ => {}
        }
        let whole = chip(model_w[usize::from(picker_chev)], picker_chev);
        push(if t.model_whole { whole } else { whole.min(narrow::MODEL_FLOOR) });
        if let Some(w) = effort_w.filter(|_| t.effort) {
            push(chip(w, picker_chev));
        }
        sum + 2.0 * (count - 1) as f32
    };
    // Compare against the 7 fold thresholds inside `layout_with` so continuous pane-resize drags
    // return an unchanged step `0..=6` instead of a raw width, avoiding per-pixel `composer-dock`
    // invalidations and extra Rune layout-convergence view passes (`PASSES = 2`).
    let needs: [f32; narrow::Toolbar::FOLDS + 1] = std::array::from_fn(need);
    let step = rune::memo::layout_with(&super::super::header::scoped(scope, "composer"), move |r| {
        narrow::steps(Some(r[2] - 16.0), narrow::Toolbar::FOLDS, |k| needs[k])
    })
    .unwrap_or(0);
    narrow::Toolbar::after(step)
}

fn agent_icon(s: &App, p: &Pal, name: &str) -> El {
    session_view::pickers::view::agent_icon(s, p, name)
}
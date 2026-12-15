use opencode_kit::model::Transcript;

use crate::{App, Source};

/// Returns the first user prompt of the run containing `msg` (matching `TurnDiffs`'s storage key
/// so mid-run steers still resolve the run's ready diff).
pub(super) fn turn_prompt_for_msg<'a>(t: &'a Transcript, msg: &str) -> Option<&'a str> {
    let pos = t.messages.iter().position(|m| m.id() == msg)?;
    let run_begin = t.messages[..pos]
        .iter()
        .rposition(|m| {
            matches!(
                m,
                opencode_kit::model::Message::Notice(n)
                    if n.kind == opencode_kit::model::NoticeKind::Idle
            )
        })
        .map_or(0, |i| i + 1);
    t.messages[run_begin..pos].iter().find_map(|m| match m {
        opencode_kit::model::Message::User { id, .. } => Some(id.as_str()),
        _ => None,
    })
}

/// Normalizes a script-reported file path into the exact `SessionFiles::docs` key used by
/// `opencode-feature-files` for both workspace-relative files and outside absolute paths.
pub(super) fn script_doc_path(path: &str, directory: Option<&str>) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || browser_policy::is_raw_unc_href(trimmed) {
        return None;
    }
    if crate::files::data::is_virtual(trimmed) {
        let key = crate::files::data::document_path(trimmed);
        return (!key.is_empty()).then_some(key);
    }
    if opencode_kit::path::is_absolute(trimmed) {
        if let Some(dir) = directory.filter(|d| !d.is_empty())
            && let Some(rel) = crate::files::data::relative_path(trimmed, dir)
        {
            return Some(rel);
        }
        let key = crate::files::data::document_path(trimmed);
        return (!key.is_empty()).then_some(key);
    }
    let fwd = trimmed.replace('\\', "/");
    let rel = crate::files::data::normalize_path(fwd.trim_start_matches("./"));
    (!rel.is_empty()).then_some(rel)
}

pub(super) fn can_auto_read_script_file(app: &App, dir: Option<&str>, key: &str) -> bool {
    match &*rune::Tracked::untracked(&app.source) {
        Source::Live { .. } => dir.is_some_and(|d| {
            !d.is_empty() || (!crate::files::data::is_virtual(key) && opencode_kit::path::is_absolute(key))
        }),
        Source::Fixture => !rune::Tracked::untracked(&app.fixture_run.fixture).is_null(),
    }
}

pub(super) fn script_change_in_transcript(t: &Transcript, change: &str) -> bool {
    t.messages.iter().any(|m| {
        let a: &opencode_kit::model::Assistant = match m {
            opencode_kit::model::Message::Assistant(a) => a,
            opencode_kit::model::Message::Note { step, .. } => step,
            _ => return false,
        };
        let Some(rest) = change.strip_prefix(a.id.as_str()).and_then(|r| r.strip_prefix('-')) else {
            return false;
        };
        a.parts.iter().any(|p| {
            matches!(
                p,
                opencode_kit::model::Part::Tool(tp)
                    if rest.strip_prefix(&*tp.id).is_some_and(|tail| tail.starts_with("-file-"))
            )
        })
    })
}

/// True when any currently open script file disclosure in `session` still references `key`.
pub(super) fn has_open_script_disclosure(app: &App, session: &str, dir: Option<&str>, key: &str) -> bool {
    let Some(t) = rune::Tracked::untracked(&app.transcripts).get(session) else {
        return false;
    };
    let expanded = rune::Tracked::untracked(&app.timeline_fx.expanded);
    if expanded.iter().any(|k| {
        let Some((change, shown)) = k.strip_prefix("tool:").and_then(|r| r.split_once("/file:")) else {
            return false;
        };
        change.contains("-file-")
            && script_doc_path(shown, dir).as_deref() == Some(key)
            && script_change_in_transcript(t, change)
    }) {
        return true;
    }
    if !rune::Tracked::untracked(&app.settings)
        .timeline_detail
        .expanded(session_view::detail::Category::Edit)
    {
        return false;
    }
    let mut run_discs: Vec<(&str, String, bool)> = Vec::new();
    let flush = |run: &mut Vec<(&str, String, bool)>| {
        run.drain(..).any(|(_, disc, has_lazy)| {
            has_lazy && expanded.get(&disc).is_none_or(session_view::disclosure::Disclosure::is_open)
        })
    };
    for m in &t.messages {
        let a: &opencode_kit::model::Assistant = match m {
            opencode_kit::model::Message::Assistant(a) => a,
            opencode_kit::model::Message::Note { step, .. } => step,
            _ => {
                if flush(&mut run_discs) {
                    return true;
                }
                continue;
            }
        };
        for p in &a.parts {
            let opencode_kit::model::Part::Tool(tp) = p else {
                if flush(&mut run_discs) {
                    return true;
                }
                continue;
            };
            let mut had_change = false;
            for (raw_index, file) in session_view::activity::rules::script_change_summaries(
                tp.name.as_str(),
                &tp.status,
                tp.payload.summary(),
            ) {
                had_change = true;
                let expandable = file.is_card()
                    || file.status != Some(opencode_kit::model::FileChangeStatus::Deleted);
                if expandable && script_doc_path(&file.file, dir).as_deref() == Some(key) {
                    let is_lazy = !file.is_card();
                    match run_discs.iter_mut().find(|entry| entry.0 == &*file.file) {
                        Some((_, _, has_lazy)) => *has_lazy |= is_lazy,
                        None => {
                            let shown = session_view::tools::relative(&file.file, dir);
                            let disc = session_view::tools::sub_key(
                                &session_view::tools::script::change_id(&a.id, &tp.id, raw_index),
                                format!("file:{shown}"),
                            );
                            run_discs.push((&file.file, disc, is_lazy));
                        }
                    }
                }
            }
            if (!had_change || tp.payload.summary().has_clean_output()) && flush(&mut run_discs) {
                return true;
            }
        }
    }
    flush(&mut run_discs)
}

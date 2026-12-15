/// Where the Dock icon comes from: the bundle's own `.icns`, or the one compiled into the exe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DockIcon {
    Bundle(std::path::PathBuf),
    EmbeddedTeams,
    EmbeddedOpencode,
}

/// The Dock icon this exe asks for. A macOS bundle keeps its own icon (whatever `CFBundleIconFile`
/// names), so a hand-made bundle with `AppIcon.icns` is never overridden by the OpenCode icon
/// compiled into the exe; only an unbundled run sets an embedded one, and a Teams run sets the
/// OpenTeams mark.
pub(crate) fn dock_icon(exe: Option<&std::path::Path>, teams: bool) -> DockIcon {
    if let Some(icon) = exe.and_then(bundle_icon) {
        return DockIcon::Bundle(icon);
    }
    if teams { DockIcon::EmbeddedTeams } else { DockIcon::EmbeddedOpencode }
}

/// `exe`'s bundle `Contents/Resources` icon, when the exe sits in `…/<name>.app/Contents/MacOS`.
fn bundle_icon(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()? != "Contents" || contents.parent()?.extension()? != "app" {
        return None;
    }
    let resources = contents.join("Resources");
    for name in ["AppIcon.icns", "icon.icns"] {
        let icon = resources.join(name);
        if icon.is_file() {
            return Some(icon);
        }
    }
    std::fs::read_dir(&resources).ok()?.flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|ext| ext == "icns"))
}

/// `--dock-icon-probe[=<exe>]`: what the Dock icon would be for `exe` (this exe by default), as
/// one JSON line, then exit. Proof runs point it at a bundle they built.
pub fn dock_icon_probe_if_asked() {
    let Some(probe) = rune::extra_args().iter().find_map(|a| a.strip_prefix("--dock-icon-probe").map(str::to_owned)) else { return };
    let exe = probe
        .strip_prefix('=')
        .filter(|path| !path.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let (source, path) = match dock_icon(exe.as_deref(), crate::teams::enabled()) {
        DockIcon::Bundle(path) => ("bundle", path.display().to_string()),
        DockIcon::EmbeddedTeams => ("embedded-teams", String::new()),
        DockIcon::EmbeddedOpencode => ("embedded-opencode", String::new()),
    };
    println!("{{\"source\":\"{source}\",\"path\":\"{}\"}}", path.replace('\\', "\\\\").replace('"', "\\\""));
    std::process::exit(0);
}


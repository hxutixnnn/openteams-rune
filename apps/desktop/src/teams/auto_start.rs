use crate::App;

use super::TEAMS;

#[cfg(target_os = "macos")]
const LABEL: &str = "io.github.hxutixnnn.openteams-rune";

#[cfg(target_os = "macos")]
fn plist_path() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME").filter(|value| !value.is_empty()).map(std::path::PathBuf::from)?;
    Some(home.join("Library/LaunchAgents").join(format!("{LABEL}.plist")))
}

#[cfg(target_os = "macos")]
fn escape(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(target_os = "macos")]
fn apply(enabled: bool) -> Result<(), String> {
    let path = plist_path().ok_or("Could not find your home folder.")?;
    if !enabled {
        match std::fs::remove_file(&path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        }
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let exe = escape(&exe.to_string_lossy());
    let parent = path.parent().ok_or("Could not find LaunchAgents.")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n<key>Label</key>\n<string>{LABEL}</string>\n<key>ProgramArguments</key>\n<array>\n<string>{exe}</string>\n</array>\n<key>RunAtLoad</key>\n<true/>\n</dict>\n</plist>\n"
    );
    std::fs::write(&path, body).map_err(|error| error.to_string())
}

#[cfg(not(target_os = "macos"))]
fn apply(_enabled: bool) -> Result<(), String> {
    Ok(())
}

pub(super) fn sync(s: &mut App) {
    let wanted = s.settings.teams_auto_start;
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.auto_start_applied == Some(wanted) {
        return;
    }
    slot.auto_start_applied = Some(wanted);
    if let Err(error) = apply(wanted) {
        crate::status_toast::fail(s, "Could not update auto-start", &error);
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNNotificationSound,
        UNUserNotificationCenter,
    };

    pub fn request_authorization() {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let handler = block2::RcBlock::new(|_granted: objc2::runtime::Bool, _error: *mut NSError| {});
        let _ = center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &handler,
        );
    }

    pub fn post(title: &str, body: &str, thread: &str, identifier: &str) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = UNMutableNotificationContent::new();
        let title_ns = NSString::from_str(title);
        let body_ns = NSString::from_str(body);
        let thread_ns = NSString::from_str(thread);
        let id_ns = NSString::from_str(identifier);
        content.setTitle(&title_ns);
        content.setBody(&body_ns);
        content.setThreadIdentifier(&thread_ns);
        let sound = UNNotificationSound::defaultSound();
        content.setSound(Some(&sound));
        let req = UNNotificationRequest::requestWithIdentifier_content_trigger(&id_ns, &content, None);
        center.addNotificationRequest_withCompletionHandler(&req, None);
    }

    pub fn set_badge(label: Option<&str>) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        let tile = app.dockTile();
        match label {
            Some(text) => {
                let ns = NSString::from_str(text);
                tile.setBadgeLabel(Some(&ns));
            }
            None => tile.setBadgeLabel(None),
        }
    }
}

pub fn request_authorization() {
    #[cfg(target_os = "macos")]
    mac::request_authorization();
}

pub fn post(title: &str, body: &str, thread: &str, identifier: &str) {
    #[cfg(target_os = "macos")]
    mac::post(title, body, thread, identifier);
    #[cfg(not(target_os = "macos"))]
    let _ = (title, body, thread, identifier);
}

pub fn set_badge(label: Option<&str>) {
    #[cfg(target_os = "macos")]
    mac::set_badge(label);
    #[cfg(not(target_os = "macos"))]
    let _ = label;
}

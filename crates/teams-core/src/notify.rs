#[cfg(target_os = "macos")]
mod mac {
    use objc2_foundation::{NSArray, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNNotificationSound,
        UNTimeIntervalNotificationTrigger, UNUserNotificationCenter,
    };

    pub fn request_authorization() {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let handler = block2::RcBlock::new(|_granted: objc2::runtime::Bool, _error: *mut NSError| {});
        let _ = center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &handler,
        );
    }

    fn content(title: &str, body: &str, thread: &str, sound: bool) -> objc2::rc::Retained<UNMutableNotificationContent> {
        let content = UNMutableNotificationContent::new();
        let title_ns = NSString::from_str(title);
        let body_ns = NSString::from_str(body);
        let thread_ns = NSString::from_str(thread);
        content.setTitle(&title_ns);
        content.setBody(&body_ns);
        content.setThreadIdentifier(&thread_ns);
        if sound {
            let sound = UNNotificationSound::defaultSound();
            content.setSound(Some(&sound));
        } else {
            content.setSound(None);
        }
        content
    }

    pub fn post(title: &str, body: &str, thread: &str, identifier: &str, sound: bool) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = content(title, body, thread, sound);
        let id_ns = NSString::from_str(identifier);
        let req = UNNotificationRequest::requestWithIdentifier_content_trigger(&id_ns, &content, None);
        center.addNotificationRequest_withCompletionHandler(&req, None);
    }

    pub fn schedule(title: &str, body: &str, thread: &str, identifier: &str, after_secs: f64, sound: bool) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = content(title, body, thread, sound);
        let id_ns = NSString::from_str(identifier);
        let trigger = UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(after_secs.max(1.0), false);
        let req = UNNotificationRequest::requestWithIdentifier_content_trigger(&id_ns, &content, Some(&trigger));
        center.addNotificationRequest_withCompletionHandler(&req, None);
    }

    pub fn cancel(identifier: &str) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let id_ns = NSString::from_str(identifier);
        let ids = NSArray::from_slice(&[&*id_ns]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }

    pub fn set_badge(count: usize) {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSApplication;
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        let tile = app.dockTile();
        if count == 0 {
            tile.setBadgeLabel(None);
        } else {
            let value = count.to_string();
            let label = NSString::from_str(&value);
            tile.setBadgeLabel(Some(&label));
        }
    }

}

pub fn request_authorization() {
    #[cfg(target_os = "macos")]
    mac::request_authorization();
}

pub fn post(title: &str, body: &str, thread: &str, identifier: &str, sound: bool) {
    #[cfg(target_os = "macos")]
    mac::post(title, body, thread, identifier, sound);
    #[cfg(not(target_os = "macos"))]
    let _ = (title, body, thread, identifier, sound);
}

pub fn schedule(title: &str, body: &str, thread: &str, identifier: &str, after_secs: f64, sound: bool) {
    #[cfg(target_os = "macos")]
    mac::schedule(title, body, thread, identifier, after_secs, sound);
    #[cfg(not(target_os = "macos"))]
    let _ = (title, body, thread, identifier, after_secs, sound);
}

pub fn cancel(identifier: &str) {
    #[cfg(target_os = "macos")]
    mac::cancel(identifier);
    #[cfg(not(target_os = "macos"))]
    let _ = identifier;
}

pub fn set_badge(count: usize) {
    #[cfg(target_os = "macos")]
    mac::set_badge(count);
    #[cfg(not(target_os = "macos"))]
    let _ = count;
}

//! System notifications. The sound is the page's, so that both systems stay silent.
use tauri::{AppHandle, Builder, Wry};

/// Windows needs its plugin registered. macOS talks to the system directly.
pub(crate) fn with_notifications(builder: Builder<Wry>) -> Builder<Wry> {
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_notification::init());
    builder
}

pub(crate) fn show_notification(app: &AppHandle, title: String, message: String) {
    #[cfg(target_os = "macos")]
    let shown = app.run_on_main_thread(move || show(&title, &message));
    #[cfg(windows)]
    let shown = {
        use tauri_plugin_notification::NotificationExt;
        app.notification().builder().title(title).body(message).show()
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let shown: tauri::Result<()> = {
        let _ = (app, title, message);
        Ok(())
    };
    if let Err(error) = shown {
        eprintln!("[notice] 系统通知未发出：{error}");
    }
}

/// macOS asks the user once whether the app may notify. The older interface that
/// needs no answer shows nothing any more. macOS 27 refuses without asking while the
/// app has no Apple developer signature (measured 2027-01-01); sound and Dock remain.
#[cfg(target_os = "macos")]
fn show(title: &str, message: &str) {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNUserNotificationCenter,
    };
    // Outside an app bundle, as in development, asking for the center ends the process.
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(message));
    let id = NSString::from_str(&uuid::Uuid::new_v4().to_string());
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let sender = center.clone();
    let answered = RcBlock::new(move |allowed: Bool, _: *mut NSError| {
        if allowed.as_bool() {
            sender.addNotificationRequest_withCompletionHandler(&request, None);
        } else {
            eprintln!("[notice] 系统没有允许通知");
        }
    });
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &answered);
}

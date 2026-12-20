//! The parts of the app that only exist on a phone.
//!
//! Android gives a native process very little directly: the directory it may
//! write to, the clipboard and the soft keyboard are all Java-side, reached
//! through the `Activity` the system handed us at startup. [`init`] keeps
//! that handle for the rest of the program, which is why everything here is
//! a free function rather than something passed down through the UI.
//!
//! Nothing in here is load-bearing for the chat itself: every function
//! fails quietly, because a phone with an unusual clipboard is not a reason
//! to refuse to start.

use std::path::PathBuf;
use std::sync::OnceLock;

use slint::android::AndroidApp;

/// The activity handle, set once from `android_main` before anything else
/// runs (see `crate::android_main`).
static APP: OnceLock<AndroidApp> = OnceLock::new();

/// Remembers the activity and sends Rust's own output somewhere visible.
///
/// A phone has no stderr to read: without this, a panic in the network task
/// is simply a window that stops updating. With it, everything the app
/// prints - panics included - lands in `adb logcat -s CDB`.
pub fn init(app: AndroidApp) {
    let _ = APP.set(app);

    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("CDB"),
    );

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{info}");
        previous(info);
    }));
}

/// The activity handle, or `None` if called before [`init`] - which cannot
/// happen through `android_main`, but keeps this module honest for tests.
pub fn app() -> Option<&'static AndroidApp> {
    APP.get()
}

/// This app's private directory, which is the only place it may write
/// without asking for a permission.
///
/// Everything in it belongs to this package alone and goes with the app when
/// it is uninstalled - including the identity key in `config.toml`, which is
/// why uninstalling is the one way to lose a Peer ID here (see
/// `config::config_path`).
pub fn data_dir() -> Option<PathBuf> {
    app()?.internal_data_path()
}

/// Puts `text` on the system clipboard.
///
/// There is no X11/Wayland/Win32 clipboard on Android for `arboard` to talk
/// to: the clipboard is `ClipboardManager`, a Java service, so this is the
/// JNI spelling of
///
/// ```java
/// ((ClipboardManager) activity.getSystemService("clipboard"))
///     .setPrimaryClip(ClipData.newPlainText("CDB", text));
/// ```
///
/// Returns whether it went through, so the caller can say so rather than
/// claiming a copy that never happened.
pub fn copy_to_clipboard(text: &str) -> bool {
    match clipboard_copy(text) {
        Ok(()) => true,
        Err(err) => {
            log::warn!("clipboard copy failed: {err}");
            false
        }
    }
}

fn clipboard_copy(text: &str) -> Result<(), jni::errors::Error> {
    use jni::objects::JObject;

    let Some(app) = app() else {
        return Err(jni::errors::Error::NullPtr("no Android activity"));
    };

    // SAFETY: the pointers come from the activity the system started us
    // with and stay valid for as long as the process does. The JObject is a
    // borrowed reference - dropping it frees nothing - so the activity's own
    // reference is left alone.
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };

    // Context.CLIPBOARD_SERVICE. Spelled out rather than read back from the
    // class: it is a compile-time constant in Java, so the field would not
    // be there to read on every version.
    let service = env.new_string("clipboard")?;
    let manager = env
        .call_method(
            &activity,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[(&service).into()],
        )?
        .l()?;
    if manager.is_null() {
        return Err(jni::errors::Error::NullPtr("no ClipboardManager"));
    }

    let label = env.new_string("CDB")?;
    let value = env.new_string(text)?;
    let clip = env
        .call_static_method(
            "android/content/ClipData",
            "newPlainText",
            "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
            &[(&label).into(), (&value).into()],
        )?
        .l()?;
    env.call_method(
        &manager,
        "setPrimaryClip",
        "(Landroid/content/ClipData;)V",
        &[(&clip).into()],
    )?;
    Ok(())
}

/// Asks for the soft keyboard.
///
/// Focusing the message box only decides where keystrokes go; on a phone
/// there are no keystrokes until the keyboard is actually up, so the two
/// have to be asked for separately (see `AppState::leave_typing_mode` and
/// `raise_and_focus` in `lib.rs`).
pub fn show_soft_keyboard() {
    if let Some(app) = app() {
        app.show_soft_input(true);
    }
}

/// Puts the soft keyboard away, giving the chat back the half of the screen
/// it was using.
pub fn hide_soft_keyboard() {
    if let Some(app) = app() {
        app.hide_soft_input(false);
    }
}

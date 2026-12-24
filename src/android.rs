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
    with_activity(|env, activity| {
        // Context.CLIPBOARD_SERVICE. Spelled out rather than read back from
        // the class: it is a compile-time constant in Java, so the field
        // would not be there to read on every version.
        let service = env.new_string("clipboard")?;
        let manager = env
            .call_method(
                activity,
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
    })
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

/// Whether the user has let this app install packages, and a plain
/// explanation when they have not.
///
/// The JNI spelling of
///
/// ```java
/// activity.getPackageManager().canRequestPackageInstalls()
/// ```
///
/// which is the switch behind "Install unknown apps" in system settings.
/// Having `REQUEST_INSTALL_PACKAGES` in the manifest only buys the right to
/// ask; this is the answer.
pub fn can_install_packages() -> anyhow::Result<()> {
    match package_installs_allowed() {
        Ok(true) => Ok(()),
        Ok(false) => anyhow::bail!(
            "Android has not been told to let CDB install apps. Turn on \
             \"Install unknown apps\" for CDB in Settings, or install the \
             new version by hand."
        ),
        Err(err) => anyhow::bail!("could not ask Android about installing: {err}"),
    }
}

fn package_installs_allowed() -> Result<bool, jni::errors::Error> {
    with_activity(|env, activity| {
        let manager = env
            .call_method(
                activity,
                "getPackageManager",
                "()Landroid/content/pm/PackageManager;",
                &[],
            )?
            .l()?;
        env.call_method(&manager, "canRequestPackageInstalls", "()Z", &[])?.z()
    })
}

/// Hands a downloaded APK to Android's own installer.
///
/// An app cannot replace its own APK: installing is the system's job, and
/// the most a program may do is ask. This is the JNI spelling of
///
/// ```java
/// PackageInstaller installer = activity.getPackageManager().getPackageInstaller();
/// int id = installer.createSession(new SessionParams(MODE_FULL_INSTALL));
/// try (Session session = installer.openSession(id);
///      OutputStream out = session.openWrite("cdb", 0, apk.length)) {
///     out.write(apk);
///     session.fsync(out);
/// }
/// session.commit(PendingIntent.getBroadcast(...).getIntentSender());
/// ```
///
/// `commit` is where it leaves our hands: Android puts up its own
/// confirmation, and if the user agrees it replaces the app and stops this
/// process. Nothing comes back here either way - telling the result apart
/// would need a `BroadcastReceiver`, which means Java inside the APK, and
/// this one has none. So the caller says "Android is asking you" and stops
/// there, which is also the honest description of what has happened.
///
/// The APK still has to be signed with the same APK signing key as the
/// installed app or the system refuses it. That is a different signature
/// from the root one the updater has already checked (see `update`), and
/// neither stands in for the other.
///
/// The bytes are never written to a file: they go straight into the install
/// session, so an update that is interrupted leaves nothing behind.
pub fn install_apk(apk: &[u8]) -> anyhow::Result<()> {
    hand_to_installer(apk).map_err(|err| {
        // The exception, if there was one, has already been written to
        // logcat by `with_activity`; what is left is something to show on
        // the screen of a phone with no logcat attached to it.
        anyhow::anyhow!("Android refused the install: {err}")
    })
}

/// How much of the APK goes into one JNI call. A Java byte[] is copied out
/// of our buffer, so this is the size of the temporary - small enough not to
/// matter, large enough that a twelve-megabyte APK is a few dozen calls and
/// not a few thousand.
const WRITE_CHUNK: usize = 512 * 1024;

/// `PackageInstaller.SessionParams.MODE_FULL_INSTALL`, which is a Java
/// compile-time constant and so cannot be read back from the class.
const MODE_FULL_INSTALL: i32 = 1;
/// `PendingIntent.FLAG_UPDATE_CURRENT`.
const FLAG_UPDATE_CURRENT: i32 = 0x0800_0000;
/// `PendingIntent.FLAG_MUTABLE`, which exists from API 31 and is required
/// there for an intent the system fills in. Older versions have no such
/// flag, and passing it would be asking for `IllegalArgumentException`.
const FLAG_MUTABLE: i32 = 0x0200_0000;

fn hand_to_installer(apk: &[u8]) -> Result<(), jni::errors::Error> {
    use jni::objects::JValue;

    with_activity(|env, activity| {
        let manager = env
            .call_method(
                activity,
                "getPackageManager",
                "()Landroid/content/pm/PackageManager;",
                &[],
            )?
            .l()?;
        let installer = env
            .call_method(
                &manager,
                "getPackageInstaller",
                "()Landroid/content/pm/PackageInstaller;",
                &[],
            )?
            .l()?;

        let params = env.new_object(
            "android/content/pm/PackageInstaller$SessionParams",
            "(I)V",
            &[JValue::Int(MODE_FULL_INSTALL)],
        )?;
        let session_id = env
            .call_method(
                &installer,
                "createSession",
                "(Landroid/content/pm/PackageInstaller$SessionParams;)I",
                &[(&params).into()],
            )?
            .i()?;
        let session = env
            .call_method(
                &installer,
                "openSession",
                "(I)Landroid/content/pm/PackageInstaller$Session;",
                &[JValue::Int(session_id)],
            )?
            .l()?;

        // The name is the session's own label for the file, not a path:
        // nothing of ours is written to the filesystem here.
        let name = env.new_string("cdb")?;
        let stream = env
            .call_method(
                &session,
                "openWrite",
                "(Ljava/lang/String;JJ)Ljava/io/OutputStream;",
                &[(&name).into(), JValue::Long(0), JValue::Long(apk.len() as i64)],
            )?
            .l()?;

        for chunk in apk.chunks(WRITE_CHUNK) {
            let buffer = env.byte_array_from_slice(chunk)?;
            env.call_method(
                &stream,
                "write",
                "([BII)V",
                &[(&buffer).into(), JValue::Int(0), JValue::Int(chunk.len() as i32)],
            )?;
            // Freed as we go: otherwise every chunk's array is held until
            // the whole APK has been written.
            env.delete_local_ref(buffer)?;
        }
        env.call_method(&stream, "flush", "()V", &[])?;
        env.call_method(&session, "fsync", "(Ljava/io/OutputStream;)V", &[(&stream).into()])?;
        env.call_method(&stream, "close", "()V", &[])?;

        // Where the system reports what the user decided. Nothing in this
        // app listens for it - there is no Java in the APK to listen with -
        // but `commit` requires somewhere to send it.
        let package = env
            .call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?
            .l()?;
        let action = env.new_string("dev.cdb.chat.INSTALL_RESULT")?;
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[(&action).into()],
        )?;
        env.call_method(
            &intent,
            "setPackage",
            "(Ljava/lang/String;)Landroid/content/Intent;",
            &[(&package).into()],
        )?;

        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
        let flags = if sdk >= 31 { FLAG_UPDATE_CURRENT | FLAG_MUTABLE } else { FLAG_UPDATE_CURRENT };
        let pending = env
            .call_static_method(
                "android/app/PendingIntent",
                "getBroadcast",
                "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
                &[
                    activity.into(),
                    JValue::Int(session_id),
                    (&intent).into(),
                    JValue::Int(flags),
                ],
            )?
            .l()?;
        let sender = env
            .call_method(&pending, "getIntentSender", "()Landroid/content/IntentSender;", &[])?
            .l()?;

        // From here on it is the system's, and the user's.
        env.call_method(&session, "commit", "(Landroid/content/IntentSender;)V", &[(&sender).into()])?;
        env.call_method(&session, "close", "()V", &[])?;
        Ok(())
    })
}

/// Opens the system page where "Install unknown apps" is turned on for this
/// app, so the refusal in [`can_install_packages`] has somewhere to send
/// people.
///
/// ```java
/// startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
///                          Uri.parse("package:" + getPackageName())));
/// ```
pub fn open_install_settings() -> bool {
    match ask_for_install_permission() {
        Ok(()) => true,
        Err(err) => {
            log::warn!("could not open the install-permission settings: {err}");
            false
        }
    }
}

fn ask_for_install_permission() -> Result<(), jni::errors::Error> {
    with_activity(|env, activity| {
        let package = env
            .call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?
            .l()?;
        // `getPackageName` returns a String; JNI hands it back as a plain
        // object, and reading the characters out of it needs it typed.
        let package = jni::objects::JString::from(package);
        let package: String = env.get_string(&package)?.into();

        let text = env.new_string(format!("package:{package}"))?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[(&text).into()],
            )?
            .l()?;
        let action = env.new_string("android.settings.MANAGE_UNKNOWN_APP_SOURCES")?;
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[(&action).into(), (&uri).into()],
        )?;
        env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])?;
        Ok(())
    })
}

/// Runs `work` with a JNI environment and this app's activity, and leaves no
/// exception pending behind it.
///
/// Every Java call in this module needs the same three lines of setup, and -
/// more to the point - the same cleanup: a call that threw leaves the
/// exception hanging on the thread, where it would be thrown again by the
/// next unrelated JNI call. Describing it sends the stack trace to logcat,
/// which on a phone is the only place to read one.
fn with_activity<T>(
    work: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> Result<T, jni::errors::Error>,
) -> Result<T, jni::errors::Error> {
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

    let outcome = work(&mut env, &activity);
    if outcome.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    outcome
}

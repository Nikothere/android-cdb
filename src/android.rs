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
        Ok(false) => bail_tr!(
            "Android has not been told to let CDB install apps. Turn on \
             \"Install unknown apps\" for CDB in Settings, or install the \
             new version by hand.",
                "Android не разрешает CDB устанавливать приложения. Включите для CDB «Установку неизвестных приложений» в настройках или установите новую версию вручную.",
                "Android не дозволяє CDB встановлювати застосунки. Увімкніть для CDB «Встановлення невідомих застосунків» у налаштуваннях або встановіть нову версію вручну.",
                "Android ne dozvoljava CDB-u da instalira aplikacije. Uključite „Instaliranje nepoznatih aplikacija” za CDB u podešavanjima ili instalirajte novu verziju ručno."
        ),
        Err(err) => bail_tr!("could not ask Android about installing: {err}",
            "не удалось узнать у Android про установку: {err}",
            "не вдалося дізнатися в Android про встановлення: {err}",
            "Android nije moguće pitati za instalaciju: {err}"),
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
/// `commit` does not put up the confirmation by itself: it reports back that
/// one is needed, to a `BroadcastReceiver` - which means Java inside the APK,
/// and this one has none. So the system's confirmation for this session is
/// opened from here instead (see [`confirm_install`]). If the user agrees,
/// the system replaces the app and stops this process; what they answered
/// never comes back here either way.
///
/// The APK still has to be signed with the same APK signing key as the
/// installed app or the system refuses it. That is a different signature
/// from the root one the updater has already checked (see `update`), and
/// neither stands in for the other.
///
/// The bytes are never written to a file: they go straight into the install
/// session, so an update that is interrupted leaves nothing behind.
///
/// `forced` asks Android 12 and later not to ask, which it grants an app that
/// updates itself. If it does ask after all, so do we.
pub fn install_apk(apk: &[u8], forced: bool) -> anyhow::Result<()> {
    let confirm = |session_id| {
        if forced {
            // Replacing the app ends this process, so being here afterwards
            // means it was not replaced.
            std::thread::sleep(std::time::Duration::from_secs(15));
        }
        confirm_install(session_id)
    };
    hand_to_installer(apk, forced).and_then(confirm).map_err(|err| {
        // The exception, if there was one, has already been written to
        // logcat by `with_activity`; what is left is something to show on
        // the screen of a phone with no logcat attached to it.
        anyhow::anyhow!(tr!("Android refused the install: {err}", "Android отказал в установке: {err}", "Android відмовив у встановленні: {err}", "Android je odbio instalaciju: {err}"))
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

/// Opens the system's own "do you want to update this app?" for a session
/// that has been committed.
///
/// This is the intent the installer would have sent to a receiver, and the
/// one an app with a receiver starts in answer to it. The session is checked
/// in the background after `commit`, and the question closes itself if it is
/// opened before that has finished - so it is opened again until it stays.
fn confirm_install(session_id: i32) -> Result<(), jni::errors::Error> {
    use std::time::Duration;

    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(1200));
        open_install_question(session_id)?;
        std::thread::sleep(Duration::from_millis(1500));
        // The question is up when the focus is no longer ours.
        if !window_has_focus()? {
            return Ok(());
        }
    }
    Err(jni::errors::Error::NullPtr("the system did not ask for confirmation"))
}

fn open_install_question(session_id: i32) -> Result<(), jni::errors::Error> {
    use jni::objects::JValue;

    /// `PackageManager.MATCH_SYSTEM_ONLY`.
    const MATCH_SYSTEM_ONLY: i32 = 0x0010_0000;

    with_activity(|env, activity| {
        let action = env.new_string("android.content.pm.action.CONFIRM_INSTALL")?;
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[(&action).into()],
        )?;
        // PackageInstaller.EXTRA_SESSION_ID
        let key = env.new_string("android.content.pm.extra.SESSION_ID")?;
        env.call_method(
            &intent,
            "putExtra",
            "(Ljava/lang/String;I)Landroid/content/Intent;",
            &[(&key).into(), JValue::Int(session_id)],
        )?;
        // Addressed to the system's installer by name, so that no other app
        // can answer to the action and ask its own question instead.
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
                "resolveActivity",
                "(Landroid/content/Intent;I)Landroid/content/pm/ResolveInfo;",
                &[(&intent).into(), JValue::Int(MATCH_SYSTEM_ONLY)],
            )?
            .l()?;
        if installer.is_null() {
            return Err(jni::errors::Error::NullPtr("no system installer"));
        }
        let info = env
            .get_field(&installer, "activityInfo", "Landroid/content/pm/ActivityInfo;")?
            .l()?;
        let package = env.get_field(&info, "packageName", "Ljava/lang/String;")?.l()?;
        env.call_method(
            &intent,
            "setPackage",
            "(Ljava/lang/String;)Landroid/content/Intent;",
            &[(&package).into()],
        )?;
        env.call_method(
            activity,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[(&intent).into()],
        )?;
        Ok(())
    })
}

/// Writes the APK into an install session and commits it. Returns the
/// session's number, which is what the confirmation is asked for.
fn hand_to_installer(apk: &[u8], forced: bool) -> Result<i32, jni::errors::Error> {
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
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
        if forced && sdk >= 31 {
            // SessionParams.USER_ACTION_NOT_REQUIRED
            env.call_method(&params, "setRequireUserAction", "(I)V", &[JValue::Int(2)])?;
        }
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

        env.call_method(&session, "commit", "(Landroid/content/IntentSender;)V", &[(&sender).into()])?;
        env.call_method(&session, "close", "()V", &[])?;
        Ok(session_id)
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

// --- ping sounds (see src/sound.rs) -------------------------------------

/// A sound being played. Dropping it stops the sound and releases the track:
/// a phone has only a few dozen of them, for every app together.
pub struct Playing {
    track: jni::objects::GlobalRef,
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = with_activity(|env, _| {
            env.call_method(&self.track, "release", "()V", &[])?;
            Ok(())
        });
    }
}

/// Plays a WAV as written by `sound::to_wav`: the plain 44-byte header, then
/// 16-bit samples. The JNI spelling of
///
/// ```java
/// AudioTrack track = new AudioTrack(
///     new AudioAttributes.Builder().setUsage(USAGE_NOTIFICATION)
///         .setContentType(CONTENT_TYPE_SONIFICATION).build(),
///     new AudioFormat.Builder().setEncoding(ENCODING_PCM_16BIT)
///         .setSampleRate(rate).setChannelMask(mask).build(),
///     samples.length, AudioTrack.MODE_STATIC, AudioManager.AUDIO_SESSION_ID_GENERATE);
/// track.write(samples, 0, samples.length);
/// track.play();
/// ```
///
/// Played as a notification, so it follows the phone's notification volume
/// and stays quiet when the phone is on silent.
pub fn play_wav(wav: &[u8]) -> anyhow::Result<Playing> {
    const USAGE_NOTIFICATION: i32 = 5;
    const CONTENT_TYPE_SONIFICATION: i32 = 4;
    const ENCODING_PCM_16BIT: i32 = 2;
    const CHANNEL_OUT_MONO: i32 = 4;
    const CHANNEL_OUT_STEREO: i32 = 12;
    const MODE_STATIC: i32 = 0;

    use jni::objects::JValue;

    let (Some(header), Some(samples)) = (wav.get(..44), wav.get(44..)) else {
        bail_tr!("this is not a sound that can be played", "этот файл не удалось распознать как звук", "цей файл не вдалося розпізнати як звук", "ovaj zvuk nije moguće pustiti");
    };
    let mask = if header[22] == 1 { CHANNEL_OUT_MONO } else { CHANNEL_OUT_STEREO };
    let rate = i32::from_le_bytes([header[24], header[25], header[26], header[27]]);

    with_activity(|env, _| {
        let builder = env.new_object("android/media/AudioAttributes$Builder", "()V", &[])?;
        for (setter, value) in
            [("setUsage", USAGE_NOTIFICATION), ("setContentType", CONTENT_TYPE_SONIFICATION)]
        {
            env.call_method(
                &builder,
                setter,
                "(I)Landroid/media/AudioAttributes$Builder;",
                &[JValue::Int(value)],
            )?;
        }
        let attributes = env
            .call_method(&builder, "build", "()Landroid/media/AudioAttributes;", &[])?
            .l()?;

        let builder = env.new_object("android/media/AudioFormat$Builder", "()V", &[])?;
        for (setter, value) in [
            ("setEncoding", ENCODING_PCM_16BIT),
            ("setSampleRate", rate),
            ("setChannelMask", mask),
        ] {
            env.call_method(
                &builder,
                setter,
                "(I)Landroid/media/AudioFormat$Builder;",
                &[JValue::Int(value)],
            )?;
        }
        let format = env
            .call_method(&builder, "build", "()Landroid/media/AudioFormat;", &[])?
            .l()?;

        let track = env.new_object(
            "android/media/AudioTrack",
            "(Landroid/media/AudioAttributes;Landroid/media/AudioFormat;III)V",
            &[
                (&attributes).into(),
                (&format).into(),
                JValue::Int(samples.len() as i32),
                JValue::Int(MODE_STATIC),
                JValue::Int(0),
            ],
        )?;
        // Made before anything else can fail, so that it is released.
        let playing = Playing { track: env.new_global_ref(&track)? };
        let bytes = env.byte_array_from_slice(samples)?;
        let written = env
            .call_method(
                &track,
                "write",
                "([BII)I",
                &[(&bytes).into(), JValue::Int(0), JValue::Int(samples.len() as i32)],
            )?
            .i()?;
        if written < 0 {
            return Err(jni::errors::Error::NullPtr("AudioTrack took no samples"));
        }
        env.call_method(&track, "play", "()V", &[])?;
        Ok(playing)
    })
    .map_err(|err| anyhow::anyhow!("{err}"))
}

/// One audio file the phone knows about.
#[derive(Debug, Clone)]
pub struct AudioFile {
    /// Its number in the system's media list, which is how it is opened.
    id: i64,
    pub name: String,
    pub seconds: u64,
    pub bytes: u64,
}

/// What the app asks to read, each with a permission of its own.
#[derive(Debug, Clone, Copy)]
pub enum Media {
    Audio,
    Photos,
}

/// Makes sure this app may read files of one kind, asking the user if it has not
/// been allowed to yet. Blocks until they answer, so never call it from the
/// UI thread.
///
/// The answer itself is delivered to Java code this app does not have, so it
/// is read off the outside: the question takes the focus away from our
/// window, and once the focus is back it has been answered.
pub fn allow_files(kind: Media) -> anyhow::Result<()> {
    let refused = || match kind {
        Media::Photos => anyhow::anyhow!(tr!(
            "CDB may not read photos. Allow it in Settings > Apps > CDB > Permissions.",
            "Нет доступа к фото. Разрешите его: Настройки > Приложения > CDB > Разрешения.",
            "Немає доступу до фото. Дозвольте його: Налаштування > Застосунки > CDB > Дозволи.",
            "CDB nema pristup fotografijama. Dozvolite ga u Podešavanja > Aplikacije > CDB > Dozvole."
        )),
        Media::Audio => anyhow::anyhow!(tr!(
            "CDB may not read audio files. Allow it in Settings > Apps > CDB > Permissions.",
            "Нет доступа к аудиофайлам. Разрешите его: Настройки > Приложения > CDB > Разрешения.",
            "Немає доступу до аудіофайлів. Дозвольте його: Налаштування > Застосунки > CDB > Дозволи.",
            "CDB nema pristup zvučnim datotekama. Dozvolite ga u Podešavanja > Aplikacije > CDB > Dozvole."
        )),
    };
    let failed = |err: jni::errors::Error| anyhow::anyhow!("{err}");

    if files_allowed(kind).map_err(failed)? {
        return Ok(());
    }
    ask_for_files(kind).map_err(failed)?;

    let wait_for_focus = |wanted: bool, tries: u32| {
        (0..tries).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            window_has_focus().unwrap_or(false) == wanted
        })
    };
    // After two refusals Android stops asking, and no question comes up.
    if wait_for_focus(false, 20) {
        wait_for_focus(true, 1200);
    }
    if files_allowed(kind).map_err(failed)? { Ok(()) } else { Err(refused()) }
}

fn media_permission(env: &mut jni::JNIEnv, kind: Media) -> Result<&'static str, jni::errors::Error> {
    // Android 13 split the one storage permission by kind of file.
    let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
    Ok(match kind {
        _ if sdk < 33 => "android.permission.READ_EXTERNAL_STORAGE",
        Media::Audio => "android.permission.READ_MEDIA_AUDIO",
        Media::Photos => "android.permission.READ_MEDIA_IMAGES",
    })
}

fn files_allowed(kind: Media) -> Result<bool, jni::errors::Error> {
    with_activity(|env, activity| {
        let permission = media_permission(env, kind)?;
        let permission = env.new_string(permission)?;
        let granted = env
            .call_method(
                activity,
                "checkSelfPermission",
                "(Ljava/lang/String;)I",
                &[(&permission).into()],
            )?
            .i()?;
        // PackageManager.PERMISSION_GRANTED
        Ok(granted == 0)
    })
}

fn ask_for_files(kind: Media) -> Result<(), jni::errors::Error> {
    with_activity(|env, activity| {
        let permission = media_permission(env, kind)?;
        let permission = env.new_string(permission)?;
        let list = env.new_object_array(1, "java/lang/String", &permission)?;
        env.call_method(
            activity,
            "requestPermissions",
            "([Ljava/lang/String;I)V",
            &[(&list).into(), jni::objects::JValue::Int(1)],
        )?;
        Ok(())
    })
}

fn window_has_focus() -> Result<bool, jni::errors::Error> {
    with_activity(|env, activity| env.call_method(activity, "hasWindowFocus", "()Z", &[])?.z())
}

/// The most files listed. Nobody scrolls further than this, and the newest
/// come first.
const MAX_AUDIO_FILES: usize = 300;

/// The audio files on the phone that can be used as a sound, newest first.
///
/// The system's media list rather than its file picker: the picker reports
/// what was chosen to `onActivityResult`, which only Java code can receive.
pub fn audio_files() -> anyhow::Result<Vec<AudioFile>> {
    query_audio_files().map_err(|err| anyhow::anyhow!("{err}"))
}

fn query_audio_files() -> Result<Vec<AudioFile>, jni::errors::Error> {
    use jni::objects::{JObject, JString, JValue};

    with_activity(|env, activity| {
        let resolver = env
            .call_method(
                activity,
                "getContentResolver",
                "()Landroid/content/ContentResolver;",
                &[],
            )?
            .l()?;
        let uri = audio_uri(env)?;
        let columns = env.new_object_array(4, "java/lang/String", JObject::null())?;
        for (index, name) in ["_id", "_display_name", "duration", "_size"].iter().enumerate() {
            let name = env.new_string(name)?;
            env.set_object_array_element(&columns, index as i32, name)?;
        }
        let filter = env.new_string(format!(
            "_size > 0 AND _size <= {}",
            crate::sound::MAX_FILE_BYTES
        ))?;
        let order = env.new_string("date_added DESC")?;
        let cursor = env
            .call_method(
                &resolver,
                "query",
                "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
                &[
                    (&uri).into(),
                    (&columns).into(),
                    (&filter).into(),
                    (&JObject::null()).into(),
                    (&order).into(),
                ],
            )?
            .l()?;
        if cursor.is_null() {
            return Ok(Vec::new());
        }

        let mut files = Vec::new();
        while files.len() < MAX_AUDIO_FILES
            && env.call_method(&cursor, "moveToNext", "()Z", &[])?.z()?
        {
            let name = env
                .call_method(&cursor, "getString", "(I)Ljava/lang/String;", &[JValue::Int(1)])?
                .l()?;
            if name.is_null() {
                continue;
            }
            let name = JString::from(name);
            let text: String = env.get_string(&name)?.into();
            env.delete_local_ref(name)?;
            if !crate::sound::can_play(&text) {
                continue;
            }
            let mut number = |column: i32| -> Result<i64, jni::errors::Error> {
                env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(column)])?.j()
            };
            files.push(AudioFile {
                id: number(0)?,
                name: text,
                // Rounded up: "0:00" would read as an empty file.
                seconds: (number(2)?.max(0) as u64).div_ceil(1000),
                bytes: number(3)?.max(0) as u64,
            });
        }
        env.call_method(&cursor, "close", "()V", &[])?;
        Ok(files)
    })
}

/// `MediaStore.Audio.Media.EXTERNAL_CONTENT_URI`.
fn audio_uri<'a>(
    env: &mut jni::JNIEnv<'a>,
) -> Result<jni::objects::JObject<'a>, jni::errors::Error> {
    env.get_static_field(
        "android/provider/MediaStore$Audio$Media",
        "EXTERNAL_CONTENT_URI",
        "Landroid/net/Uri;",
    )?
    .l()
}

/// Reads one of the files listed by [`audio_files`].
pub fn read_audio_file(file: &AudioFile) -> anyhow::Result<Vec<u8>> {
    use std::io::Read;

    let mut opened = open_audio_file(file.id).map_err(|err| anyhow::anyhow!("{err}"))?;
    let mut data = Vec::new();
    (&mut opened).take(crate::sound::MAX_FILE_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > crate::sound::MAX_FILE_BYTES {
        bail_tr!("the file is larger than {} MB", "файл больше {} МБ", "файл більший за {} МБ", "datoteka je veća od {} MB", crate::sound::MAX_FILE_BYTES / 1024 / 1024);
    }
    Ok(data)
}

fn open_audio_file(id: i64) -> Result<std::fs::File, jni::errors::Error> {
    with_activity(|env, activity| {
        let list = audio_uri(env)?;
        let uri = item_uri(env, &list, id)?;
        open_uri(env, activity, &uri, "r")
    })
}

fn resolver<'a>(
    env: &mut jni::JNIEnv<'a>,
    activity: &jni::objects::JObject,
) -> Result<jni::objects::JObject<'a>, jni::errors::Error> {
    env.call_method(activity, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()
}

/// The address of item `id` in one of the system's media lists.
fn item_uri<'a>(
    env: &mut jni::JNIEnv<'a>,
    list: &jni::objects::JObject,
    id: i64,
) -> Result<jni::objects::JObject<'a>, jni::errors::Error> {
    env.call_static_method(
        "android/content/ContentUris",
        "withAppendedId",
        "(Landroid/net/Uri;J)Landroid/net/Uri;",
        &[list.into(), jni::objects::JValue::Long(id)],
    )?
    .l()
}

fn open_uri(
    env: &mut jni::JNIEnv,
    activity: &jni::objects::JObject,
    uri: &jni::objects::JObject,
    mode: &str,
) -> Result<std::fs::File, jni::errors::Error> {
    use std::os::fd::FromRawFd;

    let resolver = resolver(env, activity)?;
    let mode = env.new_string(mode)?;
    let descriptor = env
        .call_method(
            &resolver,
            "openFileDescriptor",
            "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;",
            &[uri.into(), (&mode).into()],
        )?
        .l()?;
    if descriptor.is_null() {
        return Err(jni::errors::Error::NullPtr("no file descriptor"));
    }
    let fd = env.call_method(&descriptor, "detachFd", "()I", &[])?.i()?;
    // SAFETY: `detachFd` gives the descriptor up to the caller, so this
    // File is its only owner and closes it.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

// --- photos (see src/picture.rs) ----------------------------------------

/// The most photos offered to choose from, the newest first.
const MAX_PHOTO_FILES: usize = 120;

/// `MediaStore.Images.Media.EXTERNAL_CONTENT_URI`.
fn photo_uri<'a>(env: &mut jni::JNIEnv<'a>) -> Result<jni::objects::JObject<'a>, jni::errors::Error> {
    env.get_static_field(
        "android/provider/MediaStore$Images$Media",
        "EXTERNAL_CONTENT_URI",
        "Landroid/net/Uri;",
    )?
    .l()
}

/// The newest photos on the phone, by their numbers in the media list.
pub fn photo_files() -> anyhow::Result<Vec<i64>> {
    use jni::objects::{JObject, JValue};

    with_activity(|env, activity| {
        let resolver = resolver(env, activity)?;
        let uri = photo_uri(env)?;
        let id = env.new_string("_id")?;
        let columns = env.new_object_array(1, "java/lang/String", &id)?;
        let filter = env.new_string("_size > 0")?;
        let order = env.new_string("date_added DESC")?;
        let cursor = env
            .call_method(
                &resolver,
                "query",
                "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
                &[(&uri).into(), (&columns).into(), (&filter).into(), (&JObject::null()).into(), (&order).into()],
            )?
            .l()?;
        let mut files = Vec::new();
        if cursor.is_null() {
            return Ok(files);
        }
        while files.len() < MAX_PHOTO_FILES && env.call_method(&cursor, "moveToNext", "()Z", &[])?.z()? {
            files.push(env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(0)])?.j()?);
        }
        env.call_method(&cursor, "close", "()V", &[])?;
        Ok(files)
    })
    .map_err(|err| anyhow::anyhow!("{err}"))
}

/// The system's own small copy of a photo, as a JPEG. Android 9 has none to
/// give, and there the photo itself is read.
pub fn photo_thumbnail(id: i64, side: i32) -> anyhow::Result<Vec<u8>> {
    use jni::objects::{JByteArray, JObject, JValue};

    let small = with_activity(|env, activity| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
        if sdk < 29 {
            return Ok(None);
        }
        let resolver = resolver(env, activity)?;
        let list = photo_uri(env)?;
        let uri = item_uri(env, &list, id)?;
        let size = env.new_object("android/util/Size", "(II)V", &[JValue::Int(side), JValue::Int(side)])?;
        let bitmap = env
            .call_method(
                &resolver,
                "loadThumbnail",
                "(Landroid/net/Uri;Landroid/util/Size;Landroid/os/CancellationSignal;)Landroid/graphics/Bitmap;",
                &[(&uri).into(), (&size).into(), (&JObject::null()).into()],
            )?
            .l()?;
        let format = env
            .get_static_field("android/graphics/Bitmap$CompressFormat", "JPEG", "Landroid/graphics/Bitmap$CompressFormat;")?
            .l()?;
        let out = env.new_object("java/io/ByteArrayOutputStream", "()V", &[])?;
        env.call_method(
            &bitmap,
            "compress",
            "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z",
            &[(&format).into(), JValue::Int(80), (&out).into()],
        )?;
        let bytes = JByteArray::from(env.call_method(&out, "toByteArray", "()[B", &[])?.l()?);
        Ok(Some(env.convert_byte_array(&bytes)?))
    })
    .map_err(|err| anyhow::anyhow!("{err}"))?;
    match small {
        Some(small) => Ok(small),
        None => read_photo(id),
    }
}

/// Reads one of the photos listed by [`photo_files`].
pub fn read_photo(id: i64) -> anyhow::Result<Vec<u8>> {
    let file = with_activity(|env, activity| {
        let list = photo_uri(env)?;
        let uri = item_uri(env, &list, id)?;
        open_uri(env, activity, &uri, "r")
    })
    .map_err(|err| anyhow::anyhow!("{err}"))?;
    crate::picture::read_open(file)
}

/// The picture on the clipboard, or `None` if that is not what is on it. An
/// app that copies one leaves an address to read it at.
pub fn clipboard_photo() -> anyhow::Result<Option<Vec<u8>>> {
    use jni::objects::JValue;

    let file = with_activity(|env, activity| {
        let service = env.new_string("clipboard")?;
        let manager = env
            .call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&service).into()])?
            .l()?;
        let clip = env.call_method(&manager, "getPrimaryClip", "()Landroid/content/ClipData;", &[])?.l()?;
        if clip.is_null() || env.call_method(&clip, "getItemCount", "()I", &[])?.i()? == 0 {
            return Ok(None);
        }
        let item = env
            .call_method(&clip, "getItemAt", "(I)Landroid/content/ClipData$Item;", &[JValue::Int(0)])?
            .l()?;
        let uri = env.call_method(&item, "getUri", "()Landroid/net/Uri;", &[])?.l()?;
        if uri.is_null() {
            return Ok(None);
        }
        open_uri(env, activity, &uri, "r").map(Some)
    })
    .map_err(|err| anyhow::anyhow!("{err}"))?;
    file.map(crate::picture::read_open).transpose()
}

/// Puts a photo from the chat in the phone's gallery.
pub fn save_photo(name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;

    let mut file = with_activity(|env, activity| {
        let values = env.new_object("android/content/ContentValues", "()V", &[])?;
        for (key, value) in [("_display_name", name), ("mime_type", "image/jpeg")] {
            let (key, value) = (env.new_string(key)?, env.new_string(value)?);
            env.call_method(&values, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[(&key).into(), (&value).into()])?;
        }
        let resolver = resolver(env, activity)?;
        let list = photo_uri(env)?;
        let uri = env
            .call_method(
                &resolver,
                "insert",
                "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
                &[(&list).into(), (&values).into()],
            )?
            .l()?;
        if uri.is_null() {
            return Err(jni::errors::Error::NullPtr("the gallery took no photo"));
        }
        open_uri(env, activity, &uri, "w")
    })
    .map_err(|err| anyhow::anyhow!("{err}"))?;
    file.write_all(bytes)?;
    Ok(())
}

# CDB for Android

The same chat as `../cdb`, built as an Android app. Same protocol, same
groups, same invite codes, same administrators: a phone running this and a PC
running the desktop build are in the same room and see the same messages.

The source is a copy, not a fork with a different program in it. The chat,
the markdown, the network task and the whole administrative story are the
files you already know; what differs is listed below and marked with a `cfg`
or a `Device.mobile` in the code, so a fix to the chat is a fix to both.

This has been run on a real phone, not only built: a Galaxy A56 on Android
15 draws the UI, takes touches, keeps its identity key across restarts,
joins a group over iroh and sees the other people in it.

## Building

Two commands, and the first one takes a while - it downloads Google's SDK and
NDK (a couple of gigabytes) and a Rust toolchain that can produce Android
code, which the system `rustc` cannot:

```sh
nix-shell shell-android.nix --run ./make-apk.sh     # release/cdb.apk
adb install -r release/cdb.apk
```

That builds `arm64-v8a`, which is every Android phone from about 2016
onwards. The 32-bit ARM and x86 targets are left out on purpose: the Skia
renderer the Android backend draws with publishes prebuilt binaries for
arm64 only, so adding one of the others to `build_targets` in `Cargo.toml`
(and to `targets` in `shell-android.nix`) means building Skia itself from
source, which takes the best part of an hour.

`./make-apk.sh --debug` builds the debug profile instead, which is quicker
and much bigger.

A release APK is signed with the debug key. That is enough to sideload and
not enough for Google Play; sign it yourself with `apksigner` for that.

To see what the app is doing:

```sh
adb logcat -s CDB
```

Panics and warnings go there, because a phone has no stderr to read (see
`android::init`).

### The desktop build of this same folder

```sh
nix-shell --run 'cargo run --release'
```

The ordinary desktop app, from the same source - the quickest way to look at
a change without waiting for an emulator. It comes up in its desktop shape
(window chrome, always-on-top, the global hotkey), because the flag that
switches the UI to its phone shape is set from `cfg!(target_os = "android")`
and nothing else. `cargo test` runs the whole suite here too.

## What is different on a phone

| | Desktop | Android |
| --- | --- | --- |
| Context menu | Right-click a message | **Hold a finger on it** |
| Window | Frameless overlay, own title bar, always-on-top, see-through | An ordinary full-screen activity; those four settings are not shown |
| Global hotkey | KDE shortcut service, or an X11/Win32 key grab | None. Android gives no app the keyboard while another one is in front |
| Clipboard | X11/Wayland/Win32, via `arboard` | `ClipboardManager`, via JNI (`src/android.rs`). The invite code and Peer ID are also selectable text, which works even if that call does not |
| Config and identity key | `~/.config/p2p-chat/config.toml` | The app's private directory, `/data/data/dev.cdb.chat/files/config.toml` |
| Tap targets | Sized for a pointer | Tabs, buttons, colour swatches and list rows are sized for a finger |
| Staying connected | As long as the window is open | Android stops the app a while after it goes into the background, and the group sees you leave. Opening it again rejoins everything you were in |
| Screen edges | The window manager owns the frame | The window is the whole screen, status bar and navigation bar included, so the layout insets itself by `safe-area-insets` (and by the soft keyboard on top of that) |
| Oldest version supported | Whatever the libraries allow | Android 9 (API 28). Not a taste - see the `min_sdk_version` note in `Cargo.toml` |

Two things worth knowing beyond the table:

- **Uninstalling loses your Peer ID.** The identity key is in the app's
  private directory, which Android deletes with the app. On the desktop the
  config file outlives an uninstall; here it does not, and a new install is
  a new Peer ID - which also means any administrator appointment made out to
  the old one has lapsed.
- **The soft keyboard stays up between messages.** Sending a line on the
  desktop hands the keyboard back to whatever window the hotkey interrupted;
  on a phone there is no such window, so the message box keeps the focus and
  you can type the next line straight away. The layout leaves room for the
  keyboard itself (`keyboard-inset` in `ui/app.slint`) rather than relying on
  `windowSoftInputMode`, which the packaging tool cannot set - see the note
  in `Cargo.toml`.

## Administrators

Unchanged, and this is worth being precise about because it is the one part
where an Android build could quietly become a liability.

The Admin panel is the desktop one, roles included (see `../cdb/README.md`).
Both builds speak `PROTOCOL_VERSION` in `src/net.rs` and have to be on the
same number, so an APK from before a protocol change cannot talk to a newer
desktop build - it is told the peer runs a different build rather than
quietly misreading it.

A plain build - which is what `make-apk.sh` produces - is **the ordinary
client**: it can be appointed an administrator by the root and cannot
appoint anyone. The Admin panel's code is in it, shut, exactly as on the
desktop; a patched copy that draws the menu anyway still has nothing to sign
an order with, so every order it gave would be ignored by everyone.

The root key goes in only when asked for by name:

```sh
nix-shell shell-android.nix --run 'CDB_ROOT_BUILD=1 cargo apk build --release --lib'
```

**Never publish that APK.** Root authority cannot be revoked: anyone who
unpacks the `.so` out of it and reads the key becomes the root, permanently.
An APK is a zip file and a phone is easy to lose, which makes a root build on
Android a worse idea than a root build on a PC - appointing an administrator
from the desktop binary needs no root build on the phone at all.

`make-apk.sh` refuses to copy an APK whose native library contains the root
secret, the same way `../cdb/make-release.sh` refuses a desktop binary that
does.
Note that it reads the key out of `admin_key.hex` to know what to look for,
and that file is deliberately **not** in this copy of the repository: with no
`admin_key.hex` here, the check can still see a second 64-hex string and warn,
but only the copy next to the key can be certain. Build anything you intend
to publish in the directory that has it.

## Wire compatibility

Protocol version 5, as in `src/net.rs`, byte for byte the same as the desktop
build. A peer on another version is told the build differs rather than being
quietly misread, so everyone in a group has to be on the same version - which
includes the phones.

## How the two builds share one source

- `src/lib.rs` is the whole app. `android_main` at the bottom is what
  `NativeActivity` calls into `libp2p_chat.so`; `src/main.rs` is a desktop `main`
  that calls the same `run()`.
- `src/android.rs` is everything that only exists on a phone: the activity
  handle, the clipboard, the soft keyboard, the private data directory, and
  logcat.
- `Device.mobile` in `ui/theme.slint` is set once from Rust at startup. Every
  place the UI differs - window chrome, tap sizes, the settings that have no
  meaning on a phone - reads that flag, instead of there being a second set
  of `.slint` files to keep in step.
- `src/libcxx_hash_memory_shim.c` is one C function the Android build cannot
  start without, with the whole story in its header comment. Short version:
  `skia-bindings` downloads Skia binaries built against a libc++ no released
  NDK ships, they call one function out of it, and without that function the
  APK installs and then dies in `dlopen`. `build.rs` compiles it for Android
  only.
- Everything else is `#[cfg(target_os = "android")]` in the five places it
  has to be: the config path, the clipboard, the key grab, the focus socket,
  and the window activation.

## When a build installs and then will not start

Twice now the cause has had the same shape: the native library links happily
- a shared object may carry undefined symbols - and the phone then refuses
to load it. `adb logcat` says so plainly:

```
dlopen failed: cannot locate symbol "..."
```

This is the check that finds it before the phone does, against the API level
`Cargo.toml` declares:

```sh
nix-shell shell-android.nix --run '
S=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/aarch64-linux-android/28
llvm-nm -D --undefined-only target/aarch64-linux-android/release/libp2p_chat.so \
  | awk "{print \$2}" | sed "s/@.*//" | sort -u > /tmp/u.txt
for lib in $S/*.so; do llvm-nm -D --defined-only "$lib" | awk "{print \$3}"; done \
  | sed "s/@.*//" | sort -u > /tmp/h.txt
comm -23 /tmp/u.txt /tmp/h.txt'
```

Whatever it prints is a symbol nothing on the phone provides. For the build
in `release/` it prints nothing.

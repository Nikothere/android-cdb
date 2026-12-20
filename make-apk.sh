#!/usr/bin/env bash
#
# Builds the APK that is safe to publish, and refuses to hand over one that
# carries the root key.
#
# The same rule as make-release.sh on the desktop, and for the same reason:
# a plain build used to pick the root secret out of admin_key.hex, one such
# build went public, and since root authority cannot be revoked the only
# remedy was a new root key plus a protocol bump that cut off every older
# build. The key is opt-in at build time now (see build.rs); this script is
# the second lock, and it looks inside the APK rather than trusting the
# build.
#
# Usage:  nix-shell shell-android.nix --run ./make-apk.sh
#         nix-shell shell-android.nix --run './make-apk.sh --debug'
set -euo pipefail

cd "$(dirname "$0")"

profile="release"
if [ "${1:-}" = "--debug" ]; then
    profile="debug"
fi

if [ -z "${ANDROID_NDK_ROOT:-}" ]; then
    echo "No Android NDK in the environment. Run this inside the shell:" >&2
    echo "  nix-shell shell-android.nix --run ./make-apk.sh" >&2
    exit 1
fi

# Which key the APK is signed with.
#
# Android installs nothing unsigned, so a release build needs a keystore, and
# cargo-apk refuses to guess one. Unless you point it at your own, this uses
# the standard Android debug keystore - the same key every `adb install` of a
# debug build on this machine already uses, created here if it does not
# exist yet. It is not a secret and not a release key: it is enough to
# sideload, and not enough for Google Play.
#
# To sign with your own key instead, set both of these before running:
#   CARGO_APK_RELEASE_KEYSTORE=/path/to/your.keystore
#   CARGO_APK_RELEASE_KEYSTORE_PASSWORD=...
if [ "$profile" = "release" ] && [ -z "${CARGO_APK_RELEASE_KEYSTORE:-}" ]; then
    keystore="$HOME/.android/debug.keystore"
    if [ ! -f "$keystore" ]; then
        echo "No keystore yet - making the Android debug one at $keystore"
        mkdir -p "$(dirname "$keystore")"
        keytool -genkeypair -keystore "$keystore" -storepass android \
            -alias androiddebugkey -keypass android -keyalg RSA -keysize 2048 \
            -validity 10000 -dname "CN=Android Debug, O=Android, C=US" >/dev/null
    fi
    export CARGO_APK_RELEASE_KEYSTORE="$keystore"
    export CARGO_APK_RELEASE_KEYSTORE_PASSWORD="android"
    echo "Signing with the Android debug keystore (fine for sideloading, not for Play)."
fi

# The root's public key belongs in every build. Its private half is the
# 64-hex secret, and that is what must never leave this machine.
secret=""
[ -f admin_key.hex ] && secret="$(tr -d '[:space:]' < admin_key.hex)"

# CDB_ROOT_BUILD is unset rather than set to 0: build.rs embeds the key for
# exactly "1", so the only safe spelling is "not in the environment at all".
if [ "$profile" = "release" ]; then
    env -u CDB_ROOT_BUILD -u CDB_ADMIN_SECRET_KEY cargo apk build --release --lib
else
    env -u CDB_ROOT_BUILD -u CDB_ADMIN_SECRET_KEY cargo apk build --lib
fi

apk="target/$profile/apk/cdb.apk"
if [ ! -f "$apk" ]; then
    echo "The build produced no $apk - look at the output above." >&2
    exit 1
fi

# Everything native inside the APK, one architecture at a time: the .so is
# where a baked-in key would be, and reading it out of the APK checks what
# is actually being shipped rather than what was lying in target/.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
unzip -q -o "$apk" 'lib/*' -d "$work"

shopt -s nullglob
libs=("$work"/lib/*/*.so)
if [ ${#libs[@]} -eq 0 ]; then
    echo "REFUSING: $apk has no native library in it at all." >&2
    exit 1
fi

for lib in "${libs[@]}"; do
    if [ -n "$secret" ] && strings "$lib" | grep -qF "$secret"; then
        echo "REFUSING: $apk carries the root private key (in ${lib#$work/})." >&2
        echo "Nothing was copied to release/." >&2
        exit 1
    fi
    # Belt and braces: in a client build the compiled-in root *public* key is
    # the only bare 64-hex string there should be.
    count="$(strings "$lib" | grep -cE '^[0-9a-f]{64}$' || true)"
    if [ "$count" -gt 1 ]; then
        echo "WARNING: ${lib#$work/} holds $count 64-hex strings - check what they are." >&2
    fi
done

mkdir -p release
cp "$apk" "release/cdb.apk"
echo
echo "ok: release/cdb.apk (no root key, architectures: $(ls "$work/lib" | tr '\n' ' '))"
echo
echo "Install it with:  adb install -r release/cdb.apk"
echo "A release APK is signed with the debug key, which is fine for sideloading"
echo "and not enough for Google Play - sign it yourself (apksigner) for that."

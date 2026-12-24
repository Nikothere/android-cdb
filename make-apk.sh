#!/usr/bin/env bash
#
# Builds the APK that is safe to publish, signs it so the updater will accept
# it, and refuses to hand over one that carries the root key.
#
# The same rule as make-release.sh on the desktop, and for the same reason:
# a plain build used to pick the root secret out of admin_key.hex, one such
# build went public, and since root authority cannot be revoked the only
# remedy was a new root key plus a protocol bump that cut off every older
# build. The key is opt-in at build time now (see build.rs); this script is
# the second lock, and it looks inside the APK rather than trusting the
# build.
#
# The same key is what makes the updater possible: every client installs an
# APK the root signed and nothing else (see src/update.rs), so the APK is
# published together with the cdb.apk.sig beside it. Signing needs a root
# build - this crate's desktop binary built with CDB_ROOT_BUILD=1, or the
# desktop app's own cdb-admin, which holds the same key - so point CDB_SIGNER
# at one.
#
# Note what the two signatures are for. The root signature is checked by the
# app before it hands anything to the installer. The APK signing key below is
# checked by Android, which refuses an update signed by a different one than
# the installed app - so whichever keystore signed the APK people already
# have is the one every later release has to use.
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
# The key normally lives only beside the desktop app, so look there too:
# with no key to compare against, the check below could not refuse anything.
keyfile="admin_key.hex"
[ -f "$keyfile" ] || keyfile="../cdb/admin_key.hex"
secret=""
if [ -f "$keyfile" ]; then
    secret="$(tr -d '[:space:]' < "$keyfile")"
else
    echo "WARNING: no admin_key.hex here or in ../cdb - cannot check for the root key." >&2
fi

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
    # Not `strings | grep -q`: under pipefail that reads a match as a miss.
    if [ -n "$secret" ] && grep -aqF -- "$secret" "$lib"; then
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

# The signature every client checks before it will offer this APK to the
# installer. A release published without one can still be installed by hand,
# and the updater will say so rather than fetching it.
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
signer="${CDB_SIGNER:-./cdb-admin}"
# The desktop app's root build holds the same key and signs the same way, so
# it is the obvious fallback when this directory has no root build of its own.
[ -x "$signer" ] || signer="../cdb/cdb-admin"

# Whether that signer is one that can sign at all. A root build from before
# the updater existed does not know --sign-release and would simply open its
# window, so it is asked what it is first - with the display taken out of its
# environment, so a build that insists on a window fails instead of putting
# one on the screen.
signer_version=""
if [ -x "$signer" ]; then
    signer_version="$(env -u DISPLAY -u WAYLAND_DISPLAY timeout 20 "$signer" --version 2>/dev/null | awk '{print $2}')"
fi

rm -f release/cdb.apk.sig
if [ -n "$signer_version" ]; then
    "$signer" --sign-release release/cdb.apk "$version"
    # And the check a client makes, run here. It is the same compiled-in
    # public key on both sides, so this says the bytes and the version line
    # up - not that a second, independent build agrees.
    "$signer" --verify-release release/cdb.apk "$version"
else
    echo "WARNING: $signer cannot sign (missing, or a build from before" >&2
    echo "         --sign-release existed), so release/cdb.apk is unsigned." >&2
    echo "         Clients will refuse to update to it and will say why." >&2
    echo "         Build one:  CDB_ROOT_BUILD=1 nix-shell shell.nix --run 'cargo build --release'" >&2
    echo "         then:       cp target/release/p2p-chat cdb-admin" >&2
fi

echo
echo "Install it with:  adb install -r release/cdb.apk"
echo "Publish release/cdb.apk together with release/cdb.apk.sig, under the tag"
echo "$version (or ${version%.0}), keeping both names."
echo "A release APK is signed with the debug key, which is fine for sideloading"
echo "and not enough for Google Play - sign it yourself (apksigner) for that."

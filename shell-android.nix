#  nix-shell shell-android.nix --run ./make-apk.sh
#
# Everything needed to turn this crate into an APK: the Android SDK and NDK,
# a JDK for the packaging tools, and a Rust toolchain that can actually
# produce `aarch64-linux-android` code - which the system `rustc` cannot,
# because nixpkgs ships no standard library for that target.
#
# `shell.nix` next to this one is the desktop shell, unchanged: the same
# source builds a PC binary with it (see `src/main.rs`), which is the quick
# way to look at a change without an emulator.
#
# The SDK and NDK come from Google's repository and are a couple of
# gigabytes; the first run of this shell downloads them, and every run after
# that is instant.
{
  # Pinned by hash below rather than tracked: a Rust toolchain that moves
  # under a release build is how two builds of "the same" APK stop matching.
  rustOverlay ? import (
    builtins.fetchTarball {
      url = "https://github.com/oxalica/rust-overlay/archive/master.tar.gz";
    }
  ),
  pkgs ? import <nixpkgs> {
    overlays = [ rustOverlay ];
    config = {
      # Google's SDK is not free software, and its licence has to be
      # accepted explicitly. Both are about the SDK alone; nothing in this
      # repository changes licence.
      allowUnfree = true;
      android_sdk.accept_license = true;
    };
  },
}:

let
  # 34 is what the manifest in Cargo.toml targets.
  #
  # The NDK version is not a free choice, and this is the line to look at
  # when the app installs and then dies on startup.
  #
  # The Skia binaries that `skia-bindings` downloads for this target are
  # prebuilt - by rust-skia, with Android clang 21 (NDK 29) - and they call
  # into that libc++. An older NDK still *links*, because a shared object is
  # allowed to carry undefined symbols, and then the phone refuses to load
  # it:
  #
  #   dlopen failed: cannot locate symbol "_ZNSt6__ndk113__hash_memoryEPKvm"
  #
  # 26 and 27 both fail that way (checked: neither libc++ defines it). To
  # find the right version again after a skia-bindings upgrade, read the
  # compiler out of the binaries it downloaded:
  #
  #   llvm-strings target/*/release/build/skia-bindings-*/out/skia/libskia.a \
  #     | grep -i "clang version"
  
  ndkVersion = "29.0.14206865";
  android = pkgs.androidenv.composeAndroidPackages {
    cmdLineToolsVersion = "13.0";
    platformVersions = [ "34" ];
    buildToolsVersions = [ "34.0.0" ];
    includeNDK = true;
    ndkVersions = [ ndkVersion ];
    includeEmulator = false;
    includeSystemImages = false;
  };
  sdk = "${android.androidsdk}/libexec/android-sdk";

  # The targets worth shipping: every current phone is arm64, and 32-bit ARM
  # covers the older ones. The two x86 targets are for the emulator and are
  # left out on purpose - add them here if you want to run one.
  rust = pkgs.rust-bin.stable.latest.default.override {
    targets = [
      "aarch64-linux-android"
      "armv7-linux-androideabi"
    ];
  };
in
pkgs.mkShell {
  nativeBuildInputs = [
    rust
    pkgs.cargo-apk
    android.androidsdk
    pkgs.jdk17
    # The Skia renderer the Android backend draws with is C++: it is built
    # (or its prebuilt form unpacked and bound) during `cargo build`.
    pkgs.cmake
    pkgs.ninja
    pkgs.python3
    pkgs.pkg-config
    # make-apk.sh looks inside the APK it just built, to be sure the root
    # key is not in it.
    pkgs.unzip
  ];

  shellHook = ''
    export ANDROID_HOME="${sdk}"
    export ANDROID_SDK_ROOT="${sdk}"
    export ANDROID_NDK_HOME="${sdk}/ndk/${ndkVersion}"
    export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
    export JAVA_HOME="${pkgs.jdk17.home}"
    # skia-bindings reaches for libclang to generate its bindings, and finds
    # nothing on NixOS unless it is told where to look.
    export LIBCLANG_PATH="${pkgs.llvmPackages.libclang.lib}/lib"

    # Which compiler builds the C in the dependency tree (blake3's NEON path,
    # Skia, ring) for the phone. `cargo apk` sets these up for its own build;
    # exporting them here means a plain `cargo build --target ...` or
    # `cargo check --target ...` works too, which is how you find a mistake
    # in a minute instead of after a full packaging run.
    # skia-bindings reads this one, and only this one, when it has to build
    # Skia from source rather than download it prebuilt.
    export ANDROID_NDK="$ANDROID_NDK_ROOT"
    # The 28 in these names is the minimum API level, and has to match
    # `min_sdk_version` in Cargo.toml - see the note there about getrandom.
    ndk_bin="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin"
    export PATH="$ndk_bin:$PATH"
    export CC_aarch64_linux_android="$ndk_bin/aarch64-linux-android28-clang"
    export CXX_aarch64_linux_android="$ndk_bin/aarch64-linux-android28-clang++"
    export AR_aarch64_linux_android="$ndk_bin/llvm-ar"
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
    export CC_armv7_linux_androideabi="$ndk_bin/armv7a-linux-androideabi28-clang"
    export CXX_armv7_linux_androideabi="$ndk_bin/armv7a-linux-androideabi28-clang++"
    export AR_armv7_linux_androideabi="$ndk_bin/llvm-ar"
    export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$CC_armv7_linux_androideabi"
    echo "Android SDK: $ANDROID_HOME"
    echo "Android NDK: $ANDROID_NDK_ROOT"
    echo "Build with:  ./make-apk.sh        (or: cargo apk build --release --lib --target aarch64-linux-android)"
  '';
}

/*
 * One function, to make the prebuilt Skia binaries loadable on a phone.
 *
 * `skia-bindings` does not build Skia here: it downloads binaries built by
 * rust-skia's own CI, with its own libc++. That libc++ calls
 *
 *     std::__ndk1::__hash_memory(const void *, size_t)
 *
 * out of line - it is what std::hash of a string ends up in. Android's
 * libc++ has no such function in any released NDK (checked 26, 27 and 29:
 * not in the library, not even in the headers, which still inline the hash
 * the old way). So the library links - a shared object is allowed to carry
 * undefined symbols - and then the phone refuses to load it:
 *
 *     dlopen failed: cannot locate symbol "_ZNSt6__ndk113__hash_memoryEPKvm"
 *
 * This is that symbol, defined here. It is sound rather than merely
 * convenient: the function hashes a range of bytes and keeps nothing, and
 * every caller in this process is inside the same prebuilt Skia, so there is
 * no second implementation for these values to disagree with. Nothing
 * persists a hash, so the algorithm only has to be consistent within one
 * run.
 *
 * Written in C with an assembler label rather than in C++ in `namespace
 * std`, so that no libc++ header has to agree with it about anything.
 *
 * It can go when rust-skia ships binaries built against a released NDK's
 * libc++, or if this crate ever builds Skia from source (FORCE_SKIA_BUILD=1,
 * about an hour). Until then, removing it gives a binary that installs and
 * dies on startup. See build.rs, which compiles this only for Android.
 */

#include <stddef.h>
#include <stdint.h>

size_t cdb_libcxx_hash_memory(const void *key, size_t len)
    __asm__("_ZNSt6__ndk113__hash_memoryEPKvm");

/* MurmurHash64A, which is the shape of hash libc++ uses for this itself. */
size_t cdb_libcxx_hash_memory(const void *key, size_t len) {
    const uint64_t m = 0xc6a4a7935bd1e995ULL;
    const int r = 47;
    const unsigned char *data = (const unsigned char *)key;
    const unsigned char *end = data + (len - (len & 7));
    uint64_t h = len * m;

    for (; data != end; data += 8) {
        uint64_t k;
        /* memcpy rather than a cast: the input is not aligned. */
        __builtin_memcpy(&k, data, sizeof k);
        k *= m;
        k ^= k >> r;
        k *= m;
        h ^= k;
        h *= m;
    }

    switch (len & 7) {
    case 7: h ^= (uint64_t)data[6] << 48; /* fall through */
    case 6: h ^= (uint64_t)data[5] << 40; /* fall through */
    case 5: h ^= (uint64_t)data[4] << 32; /* fall through */
    case 4: h ^= (uint64_t)data[3] << 24; /* fall through */
    case 3: h ^= (uint64_t)data[2] << 16; /* fall through */
    case 2: h ^= (uint64_t)data[1] << 8;  /* fall through */
    case 1: h ^= (uint64_t)data[0];
            h *= m;
    }

    h ^= h >> r;
    h *= m;
    h ^= h >> r;
    return (size_t)h;
}

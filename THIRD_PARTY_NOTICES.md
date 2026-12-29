# Third-party notices

Silicon Extend's own code is licensed under the MIT licence in [`LICENSE`](LICENSE) (Copyright
Team of Silicons), which is also the licence `Cargo.toml` declares for the Rust crates. This file
lists the third-party software in this repository and in what Extend ships, and the licence each
part is used under. It was last generated on 2026-12-30 from the working tree; see
[Keeping this file current](#keeping-this-file-current).

What ships where:

| Artifact | Third-party parts it carries | Where its notices are |
|---|---|---|
| `extend` CLI (Silicon Apps archives, one per target) | Rust crates, including `silicon-accounts-client` | `licences/` in every archive, beside `bin/extend`: `LICENSE`, this file, and `THIRD_PARTY_LICENSES.txt` (every Rust crate's licence text) |
| Extend service (container image) | Rust crates, including `silicon-accounts-client` | `/usr/share/doc/silicon-extend/`: `LICENSE`, this file, `THIRD_PARTY_LICENSES.txt` |
| Mac app (`Silicon Extend.app`) | Rust crates, libwebp, the device engine (a fork of agent-device) and its bundled JavaScript packages, Node.js 22.23.3, fonts inlined in the window | `Contents/Resources/`: `LICENSE`, this file, `THIRD_PARTY_LICENSES.txt`, `engine/LICENSE`, `node/LICENSE` |
| Linux tarball and `.deb` | Rust crates, libwebp, the device engine (a fork of agent-device, including its `linux/` Python workers) and its bundled JavaScript packages, Node.js 22.23.3, fonts inlined in the window | `share/doc/silicon-extend/` (`LICENSE`, this file, `THIRD_PARTY_LICENSES.txt`), `lib/silicon-extend/engine/LICENSE`, `lib/silicon-extend/node/LICENSE` |
| Windows zip | Rust crates, fonts inlined in the window (no Node.js, no device engine) | `LICENSE`, this file and `THIRD_PARTY_LICENSES.txt` beside the executable |
| Android APK | libadb-android, spake2-android, Conscrypt/BoringSSL, Bouncy Castle, AndroidX/Compose, Kotlin, OkHttp/Okio, fonts | The app's **Open-source licences** screen: `apps/android/app/src/main/assets/open_source_licences.txt`, with the full licence texts |
| Website | Next.js, React, TanStack Query, Silicon UI, Lucide icons, the AWS and Vercel packages its server uses, the font Allo | [Website runtime dependencies](#website-runtime-dependencies) below; Allo's licence is `web/assets/fonts/allo/OFL.txt` |

## Forked and vendored components

### agent-device (fork): the device engine, `vendor/extend-engine`

- Upstream: https://github.com/callstack/agent-device, forked at `bce6f52` (v0.21.15).
- Licence: **MIT**, Copyright (c) 2026 Callstack. Text: [`vendor/extend-engine/LICENSE`](vendor/extend-engine/LICENSE),
  shipped next to the runtime in the Mac and Linux packages.
- Modified by Silicon Extend. Every change is listed, newest first, in
  [`vendor/extend-engine/FORK.md`](vendor/extend-engine/FORK.md). Silicon Extend names it
  `silicon-extend-engine` and calls it the device engine.
- Its build (`dist/`) inlines these npm packages (the fork's `tsdown.config.ts`, `deps.onlyBundle`),
  so they ship inside the Mac and Linux packages:

  | Package | Version | Licence |
  |---|---|---|
  | `@limrun/api` | 0.49.3 | Apache-2.0 |
  | `agent-base` | 7.1.4 | MIT |
  | `b4a` | 1.8.1 | Apache-2.0 |
  | `debug` | 4.4.3 | MIT |
  | `events-universal` | 1.0.1 | Apache-2.0 |
  | `eventsource-client` | 1.2.0 | MIT |
  | `eventsource-parser` | 3.1.1 | MIT |
  | `fast-fifo` | 1.3.2 | MIT |
  | `has-flag` | 4.0.0 | MIT |
  | `https-proxy-agent` | 7.0.6 | MIT |
  | `ignore` | 5.3.2, 7.0.6 | MIT |
  | `ipaddr.js` | 2.5.0 | MIT |
  | `jpeg-js` | 0.4.4 | BSD-3-Clause |
  | `ms` | 2.1.3 | MIT |
  | `pend` | 1.2.0 | MIT |
  | `pngjs` | 7.0.0 | MIT |
  | `proxy-from-env` | 2.1.0 | MIT |
  | `streamx` | 2.28.0 | MIT |
  | `supports-color` | 7.2.0 | MIT |
  | `tar-stream` | 3.2.0 | MIT |
  | `text-decoder` | 1.2.7 | Apache-2.0 |
  | `undici` | 7.29.0 | MIT |
  | `undici-types` | 6.21.0, 8.3.0 | MIT |
  | `ws` | 8.21.3 | MIT |
  | `yaml` | 2.9.0 | ISC |
  | `yauzl` | 3.4.0 | MIT |

  Versions are the ones in `vendor/extend-engine/pnpm-lock.yaml`, checked on 2026-12-30.
  The fork's other workspace packages (`@agent-device/*`) are part of the fork itself.

### Node.js 22.23.3 (bundled in the Mac and Linux packages)

- Official release binary from https://nodejs.org/dist/v22.23.3/, checked against the pinned
  SHA-256 in `apps/desktop/macos/node-sha256.txt` and `apps/desktop/linux/node-sha256.txt`.
- Licence: **MIT** for Node.js itself. The `node` binary also contains third-party code (among it
  V8, libuv, OpenSSL, ICU, zlib, c-ares, llhttp, nghttp2 and Brotli) under the licences its
  `LICENSE` file lists. Packaging copies that `LICENSE` next to the binary (`node/LICENSE`) and
  ships nothing else from the Node.js distribution (no npm).

### libadb-android 3.1.1 (vendored and modified, Android app)

- Upstream: https://github.com/MuntashirAkon/libadb-android, tag 3.1.1, commit
  `c849886ebc6d48e7b46d967e78a6bb65c90c3b74`. Copyright (C) Muntashir Al-Islam.
- Offered under **GPL-3.0-or-later OR Apache-2.0**; Silicon Extend uses it under the
  **Apache License 2.0**. Parts are also under BSD-3-Clause (Copyright 2013 Cameron Gutman;
  Copyright 2020 Sam Palmer) and MIT (Copyright 2013 Google Inc.).
- Texts: [`apps/android/vendor/libadb/COPYING`](apps/android/vendor/libadb/COPYING) and
  [`apps/android/vendor/libadb/LICENSES/`](apps/android/vendor/libadb/LICENSES).
- Modified by Silicon Extend (`AdbConnection`, `AdbStream`, `AdbProtocol`,
  `AbsAdbConnectionManager`, `PairingConnectionCtx`); each changed file says so at its top, and
  [`apps/android/vendor/libadb/README.extend.md`](apps/android/vendor/libadb/README.extend.md)
  lists the changes.

### spake2-android 2.2.1 (Android app)

- `com.github.MuntashirAkon.spake2-java:spake2-android:2.2.1` from JitPack, built from
  https://github.com/MuntashirAkon/spake2-java tag v2.2.1; its native library comes from
  https://github.com/MuntashirAkon/spake2-c. Copyright 2021 Muntashir Al-Islam.
- Licence: **LGPL-3.0** (spake2-c: LGPL-3.0 or later, with portions under Apache-2.0, LGPL-2.1
  and MIT). Used unmodified.
- How LGPL-3.0 section 4 is met: `libspake2.so` stays a separate shared library loaded at run
  time, its Java classes are not obfuscated (the app is not minified), the in-app notices name the
  source, and they explain how to replace either part and re-sign the APK. Its checksum is pinned
  in `apps/android/gradle/verification-metadata.xml`. Whether this approach is sufficient is
  listed for the Carbon's confirmation in `docs/history/completion-work.md`.

### libwebp (Mac and Linux apps)

- Google's WebP library, which writes screenshots as WebP. Its C source comes with the crate
  `libwebp-sys` 0.9.6 and is compiled into `extend-agent`, unmodified. The Windows app uses the Rust
  crate `image-webp` instead.
- Source: https://chromium.googlesource.com/webm/libwebp. Licence: **BSD-3-Clause** (the crate's own
  code is MIT):

  ```text
  Copyright (c) 2010, Google Inc. All rights reserved.

  Redistribution and use in source and binary forms, with or without
  modification, are permitted provided that the following conditions are
  met:

    * Redistributions of source code must retain the above copyright
      notice, this list of conditions and the following disclaimer.

    * Redistributions in binary form must reproduce the above copyright
      notice, this list of conditions and the following disclaimer in
      the documentation and/or other materials provided with the
      distribution.

    * Neither the name of Google nor the names of its contributors may
      be used to endorse or promote products derived from this software
      without specific prior written permission.

  THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
  "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
  LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
  A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
  HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
  SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
  LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
  DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
  THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
  (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
  OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
  ```

### silicon-accounts-client 0.11.0 (Extend service, client and CLI)

- Team of Silicons' own Silicon Accounts client crate, used from crates.io
  (https://crates.io/crates/silicon-accounts-client).
- Licence: **MIT**; its text is in `THIRD_PARTY_LICENSES.txt`.

## Fonts

All these families are licensed under the **SIL Open Font License, Version 1.1**. They are used
unmodified, apart from subsetting: the desktop window has latin subsets, and the website a cut of Allo
(`web/assets/fonts/allo/README.md`).

| Family | Copyright | Used in |
|---|---|---|
| IBM Plex Sans, IBM Plex Mono | Copyright © 2017 IBM Corp. with Reserved Font Name "Plex" | Desktop window (`crates/extend-agent/src/ui/page.html`, inlined from `@fontsource/ibm-plex-sans` and `@fontsource/ibm-plex-mono` 5.3.0), Android (`apps/android/app/src/main/res/font/`) |
| Source Serif 4 | Copyright 2014 - 2023 Adobe (http://www.adobe.com/), with Reserved Font Name 'Source' | Desktop window (inlined from `@fontsource/source-serif-4` 5.3.0), Android (`source_serif_4_regular.ttf`) |
| Allo | Copyright 2026 Josh Puckett (https://joshpuckett.me); Copyright (c) 2016 The Inter Project Authors (https://github.com/rsms/inter) | Website (`web/assets/fonts/allo/`) |

The OFL 1.1 text is in the Android notices file (`apps/android/app/src/main/assets/open_source_licences.txt`)
and at https://openfontlicense.org. For Allo it is in `web/assets/fonts/allo/OFL.txt`. The desktop window does
not yet ship the licence text next to the fonts (open gate in `docs/history/completion-work.md`).

## Android dependencies

The APK's full list, with versions and licence texts, is generated by
`apps/android/tools/notices/generate_notices.py` into
`apps/android/app/src/main/assets/open_source_licences.txt` and shown in the app. In summary:

| Component | Licence |
|---|---|
| libadb-android 3.1.1 (modified) | Apache-2.0 (elected from GPL-3.0-or-later OR Apache-2.0), with BSD-3-Clause and MIT parts |
| spake2-android 2.2.1 | LGPL-3.0 |
| Conscrypt 2.5.3, including BoringSSL | Apache-2.0; BoringSSL's OpenSSL-derived code under Apache-2.0 and Google's code under ISC |
| Bouncy Castle `bcprov`/`bcpkix` 1.81 | Bouncy Castle Licence (MIT-style) |
| AndroidX and Jetpack Compose, Kotlin and kotlinx, OkHttp and Okio, Guava `listenablefuture`, JSpecify, JetBrains annotations | Apache-2.0 |
| OkHttp's bundled Public Suffix List data | MPL-2.0 |
| IBM Plex Sans, IBM Plex Mono, Source Serif 4 | OFL-1.1 |

## Website runtime dependencies

| Package | Version | Licence |
|---|---|---|
| `next` | 16.3.8 | MIT |
| `react`, `react-dom` | 19.2.8 | MIT |
| `@tanstack/react-query` | 5.104.1 | MIT |
| `@teamofsilicons/silicon-ui` | 0.10.0 | MIT |
| `lucide-react` | 1.52.0 | ISC |
| `@aws-sdk/client-dynamodb` (server only) | 3.1160.0 | Apache-2.0 |
| `@vercel/oidc-aws-credentials-provider` (server only) | 3.3.17 | Apache-2.0 |

These are the direct dependencies; `web/pnpm-lock.yaml` has the packages they bring. Some styles started
from a kit under the MIT licence, Copyright (c) 2026 Elia Kuratli (`web/vendor/uiarc/LICENSE`).
Everything else in `web/package.json` is a build or test tool and is not shipped.

## Rust crates

The crates below are reachable through normal or build dependencies from the workspace crates
(`silicon-extend-cli`, `extend-service`, `extend-agent`, `extend-hosted`, `extend-driver`,
`silicon-extend-protocol` and `silicon-extend-client`) on any
platform: 633 crates. It is an over-approximation
of any one binary: it includes Windows-, macOS- and Linux-only crates and build-time crates (such as
`cc` and `cmake`) that are not linked in. Per binary: `extend` (the CLI) 265, `extend-service` 386,
`extend-agent` 534. Where a crate offers a choice (`A OR B`), Extend uses it under the permissive
option (MIT or Apache-2.0 where offered).

Crates to note:

- **MPL-2.0** (file-level copyleft): `cssparser`, `cssparser-macros`, `dtoa-short`, `selectors`
  and `option-ext`, all through `wry` (the desktop window's webview crate) in `extend-agent`.
  Used unmodified; their source is on crates.io.
- **Unicode-3.0**: the ICU4X crates (`icu_*`, `zerovec`, `yoke`, `tinystr`, …), through URL and
  IDNA handling.
- **CDLA-Permissive-2.0**: `webpki-root-certs` (Mozilla's root certificate data).
- **OpenSSL/ISC/BSD-derived crypto**: `ring`, `aws-lc-rs`/`aws-lc-sys`, `rustls-webpki`,
  `untrusted`, `curve25519-dalek`, `ed25519-dalek`, `x25519-dalek`, `subtle`.

By licence expression (as `cargo metadata` reports it, with `A/B` spelled `A OR B`):

**MIT OR Apache-2.0** (314): aead 0.5.2, aes 0.8.4, aes 0.9.3, allocator-api2 0.2.21, android_system_properties 0.1.6, anstream 1.0.0, anstyle 1.0.14, anstyle-parse 1.0.0, anstyle-query 1.1.5, anstyle-wincon 3.0.11, anyhow 1.0.104, apple-native-keyring-store 1.0.2, arc-swap 1.9.5, async-broadcast 0.7.2, async-recursion 1.1.1, async-trait 0.1.92, base64 0.22.1, base64 0.23.1, bitflags 1.3.2, bitflags 2.13.2, block-buffer 0.10.4, block-buffer 0.12.1, block-padding 0.4.2, bumpalo 3.20.3, cbc 0.2.1, cc 1.5.1, cfg-expr 0.15.8, cfg-if 1.0.5, chacha20 0.10.2, cipher 0.4.4, cipher 0.5.2, clap 4.6.7, clap_builder 4.6.7, clap_derive 4.6.7, clap_lex 1.1.1, cmake 0.1.58, colorchoice 1.0.5, cookie 0.18.2, core-foundation 0.10.1, core-foundation-sys 0.8.7, core-graphics 0.25.0, core-graphics-types 0.2.0, cpubits 0.1.1, cpufeatures 0.2.17, cpufeatures 0.3.1, crc 3.4.0, crc-catalog 2.5.0, crc-fast 1.10.0, crc32fast 1.5.2, crossbeam-channel 0.5.17, crossbeam-queue 0.3.14, crossbeam-utils 0.8.23, crypto-common 0.1.7, crypto-common 0.2.2, ctr 0.9.2, curve25519-dalek-derive 0.1.1, deranged 0.5.8, digest 0.10.7, digest 0.11.3, dirs 7.0.0, dirs-sys 0.5.0, displaydoc 0.2.7, dtoa 1.0.11, either 1.18.0, enumflags2 0.7.12, enumflags2_derive 0.7.12, errno 0.3.14, etcetera 0.11.0, fdeflate 0.3.7, ff 0.14.0, field-offset 0.3.6, find-msvc-tools 0.1.14, flate2 1.1.10, foreign-types 0.3.2, foreign-types 0.5.0, foreign-types-macros 0.2.4, foreign-types-shared 0.1.1, foreign-types-shared 0.3.1, form_urlencoded 1.2.3, futures 0.3.34, futures-channel 0.3.34, futures-core 0.3.34, futures-executor 0.3.34, futures-intrusive 0.5.0, futures-io 0.3.34, futures-macro 0.3.34, futures-sink 0.3.34, futures-task 0.3.34, futures-util 0.3.34, getrandom 0.2.17, getrandom 0.3.4, getrandom 0.4.3, glob 0.3.4, group 0.14.0, hashbrown 0.16.1, hashbrown 0.17.1, hashlink 0.11.1, heck 0.4.1, heck 0.5.0, hermit-abi 0.5.3, hex 0.4.3, hkdf 0.12.4, hkdf 0.13.0, hmac 0.12.1, hmac 0.13.0, html5ever 0.39.0, http 1.5.0, httparse 1.10.1, httpdate 1.0.3, hybrid-array 0.4.15, hyper-tls 0.6.0, idna 1.1.0, image-webp 0.2.5, inout 0.1.4, inout 0.2.2, ipnet 2.12.2, is_terminal_polyfill 1.70.2, itoa 1.0.18, jni 0.21.1, jni 0.22.4, jni-macros 0.22.4, jni-sys 0.3.1, jni-sys 0.4.1, jni-sys-macros 0.4.1, jobserver 0.1.35, js-sys 0.3.106, keyboard-types 0.8.3, keyring 4.2.0, keyring-core 1.0.0, lazy_static 1.5.0, libc 0.2.192, lock_api 0.4.14, log 0.4.34, markup5ever 0.39.0, md-5 0.11.0, mime 0.3.17, native-tls 0.2.18, ndk 0.9.0, ndk-context 0.1.1, ndk-sys 0.6.0+11769913, num 0.4.3, num-bigint 0.4.8, num-complex 0.4.6, num-conv 0.2.2, num-integer 0.1.47, num-iter 0.1.46, num-rational 0.4.2, num-traits 0.2.19, once_cell 1.21.4, once_cell_polyfill 1.70.2, opaque-debug 0.3.1, openssl-macros 0.1.1, openssl-probe 0.2.1, ordered-stream 0.2.0, parking_lot 0.12.5, parking_lot_core 0.9.12, percent-encoding 2.3.2, piper 0.2.5, pkg-config 0.3.34, png 0.18.1, powerfmt 0.2.0, ppv-lite86 0.2.21, proc-macro-crate 1.3.1, proc-macro-crate 2.0.2, proc-macro-crate 3.5.0, proc-macro-error 1.0.4, proc-macro-error-attr 1.0.4, proc-macro2 1.0.107, quick-error 2.0.1, quinn 0.11.12, quinn-proto 0.11.18, quinn-udp 0.5.15, quote 1.0.47, rand 0.10.3, rand 0.9.5, rand_chacha 0.9.0, rand_core 0.10.1, rand_core 0.6.4, rand_core 0.9.5, rand_pcg 0.10.2, regex 1.13.1, regex-automata 0.4.18, regex-lite 0.1.9, regex-syntax 0.8.11, reqwest 0.13.5, rsa 0.10.0, rustc_version 0.4.1, rustls-pki-types 1.15.1, rustls-platform-verifier 0.7.1, rustls-platform-verifier-android 0.2.0, rustversion 1.0.23, scopeguard 1.2.0, secret-service 5.2.0, security-framework 3.7.0, security-framework-sys 2.17.0, semver 1.0.28, serde 1.0.229, serde_core 1.0.229, serde_derive 1.0.229, serde_json 1.0.157, serde_path_to_error 0.1.20, serde_repr 0.1.21, serde_spanned 0.6.9, serde_urlencoded 0.7.1, serde_yaml 0.9.34+deprecated, servo_arc 0.4.3, sha1 0.10.7, sha1 0.11.0, sha2 0.10.9, sha2 0.11.0, shlex 2.0.1, signal-hook-registry 1.4.8, simdutf8 0.1.5, siphasher 1.0.4, smallvec 1.16.2, socket2 0.5.10, socket2 0.6.5, sqlx 0.9.1, sqlx-core 0.9.1, sqlx-macros 0.9.1, sqlx-macros-core 0.9.1, sqlx-mysql 0.9.1, sqlx-postgres 0.9.1, sqlx-sqlite 0.9.1, stable_deref_trait 1.2.1, string_cache 0.9.0, string_cache_codegen 0.6.1, stringprep 0.1.5, syn 1.0.109, syn 2.0.119, syn 3.0.6, system-deps 6.2.2, tao-macros 0.1.4, tempfile 3.27.0, tendril 0.5.1, terminal_size 0.4.4, thiserror 1.0.69, thiserror 2.0.21, thiserror-impl 1.0.69, thiserror-impl 2.0.21, thread_local 1.1.10, time 0.3.55, time-core 0.1.9, time-macros 0.2.32, tokio-rustls 0.26.5, toml 0.8.2, toml_datetime 0.6.3, toml_datetime 1.1.1+spec-1.1.0, toml_edit 0.19.15, toml_edit 0.20.2, toml_edit 0.25.15+spec-1.1.0, toml_parser 1.1.3+spec-1.1.0, tray-icon 0.25.1, tungstenite 0.29.0, typenum 1.20.1, unicase 2.9.0, unicode-bidi 0.3.18, unicode-normalization 0.1.25, unicode-properties 0.1.4, unicode-segmentation 1.13.3, universal-hash 0.5.1, url 2.5.9, vcpkg 0.2.15, version_check 0.9.5, wasm-bindgen 0.2.129, wasm-bindgen-futures 0.4.79, wasm-bindgen-macro 0.2.129, wasm-bindgen-macro-support 0.2.129, wasm-bindgen-shared 0.2.129, wasm-streams 0.5.0, web-sys 0.3.106, web-time 1.1.0, web_atoms 0.2.6, webp 0.3.1, winapi 0.3.9, winapi-i686-pc-windows-gnu 0.4.0, winapi-x86_64-pc-windows-gnu 0.4.0, windows 0.62.2, windows-collections 0.3.2, windows-core 0.62.2, windows-future 0.3.2, windows-implement 0.60.2, windows-interface 0.59.3, windows-link 0.101.0, windows-link 0.2.1, windows-native-keyring-store 1.1.0, windows-numerics 0.3.1, windows-result 0.4.1, windows-strings 0.5.1, windows-sys 0.45.0, windows-sys 0.52.0, windows-sys 0.59.0, windows-sys 0.61.2, windows-targets 0.42.2, windows-targets 0.52.6, windows-threading 0.2.1, windows-version 0.1.7, windows_aarch64_gnullvm 0.42.2, windows_aarch64_gnullvm 0.52.6, windows_aarch64_msvc 0.42.2, windows_aarch64_msvc 0.52.6, windows_i686_gnu 0.42.2, windows_i686_gnu 0.52.6, windows_i686_gnullvm 0.52.6, windows_i686_msvc 0.42.2, windows_i686_msvc 0.52.6, windows_x86_64_gnu 0.42.2, windows_x86_64_gnu 0.52.6, windows_x86_64_gnullvm 0.42.2, windows_x86_64_gnullvm 0.52.6, windows_x86_64_msvc 0.42.2, windows_x86_64_msvc 0.52.6, xmlparser 0.13.6, zbus-secret-service-keyring-store 1.0.1.

**MIT** (133): atk 0.18.2, atk-sys 0.18.2, atoi 2.0.0, axum 0.8.9, axum-core 0.5.6, axum-macros 0.5.1, base64-simd 0.8.0, block2 0.6.2, bytes 1.12.1, cairo-rs 0.18.5, cairo-sys-rs 0.18.2, cfg_aliases 0.2.2, combine 4.6.8, data-encoding 2.11.1, derive_more 2.1.1, derive_more-impl 2.1.1, dlopen2 0.8.2, dlopen2_derive 0.4.3, dom_query 0.28.0, dotenvy 0.15.7, endi 1.1.1, fs_extra 1.3.0, gdk 0.18.2, gdk-pixbuf 0.18.5, gdk-pixbuf-sys 0.18.0, gdk-sys 0.18.2, gdkwayland-sys 0.18.2, gdkx11 0.18.2, gdkx11-sys 0.18.2, generic-array 0.14.7, gio 0.18.4, gio-sys 0.18.1, glib 0.18.5, glib-macros 0.18.5, glib-sys 0.18.1, gobject-sys 0.18.0, gtk 0.18.2, gtk-sys 0.18.2, gtk3-macros 0.18.2, h2 0.4.19, http-body 1.1.0, http-body-util 0.1.5, http-range-header 0.4.2, hyper 1.11.1, hyper-util 0.1.21, javascriptcore-rs 1.1.2, javascriptcore-rs-sys 1.1.1, jsonwebtoken 12.0.0, libredox 0.1.25, libsqlite3-sys 0.37.0, libwebp-sys 0.9.6, libxdo 0.6.0, libxdo-sys 0.11.0, lru 0.18.5, matchers 0.2.0, memoffset 0.9.1, mime_guess 2.0.5, mio 1.2.6, new_debug_unreachable 1.0.6, nix 0.31.3, nu-ansi-term 0.50.3, objc2 0.6.4, objc2-encode 4.1.0, objc2-foundation 0.3.2, openssl-sys 0.9.117, os_info 3.15.0, outref 0.5.2, pango 0.18.3, pango-sys 0.18.0, pem 4.0.1, phf 0.13.1, phf_codegen 0.13.1, phf_generator 0.13.1, phf_macros 0.13.1, phf_shared 0.13.1, plist 1.10.1, precomputed-hash 0.1.1, quick-xml 0.42.0, redox_syscall 0.5.18, redox_users 0.5.3, schannel 0.1.29, sharded-slab 0.1.7, silicon-accounts-client 0.11.0, simd-adler32 0.3.10, slab 0.4.12, soup3 0.5.0, soup3-sys 0.5.0, spin 0.10.1, spin 0.9.9, strsim 0.11.1, synstructure 0.14.0, tokio 1.55.0, tokio-macros 2.7.2, tokio-native-tls 0.3.1, tokio-stream 0.1.19, tokio-tungstenite 0.29.0, tokio-util 0.7.19, tower 0.5.3, tower-http 0.6.11, tower-http 0.7.1, tower-layer 0.3.3, tower-service 0.3.3, tracing 0.1.44, tracing-attributes 0.1.31, tracing-core 0.1.36, tracing-log 0.2.0, tracing-serde 0.2.0, tracing-subscriber 0.3.23, try-lock 0.2.5, uds_windows 1.2.1, unsafe-libyaml 0.2.11, urlencoding 2.1.3, valuable 0.1.1, version-compare 0.2.1, vsimd 0.8.0, want 0.3.1, webkit2gtk 2.0.2, webkit2gtk-sys 2.0.2, webview2-com 0.39.1, webview2-com-macros 0.8.1, webview2-com-sys 0.39.1, winnow 0.5.40, winnow 1.0.4, x11 2.21.0, x11-dl 2.21.0, zbus 5.19.0, zbus_macros 5.19.0, zbus_names 4.3.4, zcheapstr 1.1.0, zmij 1.0.23, zvariant 5.15.0, zvariant_derive 5.15.0, zvariant_utils 4.2.0.

**Apache-2.0 OR MIT** (71): aes-gcm 0.10.3, async-channel 2.5.0, async-executor 1.14.0, async-io 2.6.0, async-lock 3.4.2, async-process 2.5.0, async-signal 0.2.14, async-task 4.7.1, atomic-waker 1.1.2, autocfg 1.5.1, base16ct 1.0.0, base64ct 1.8.3, bit-set 0.8.0, bit-vec 0.8.0, blocking 1.7.0, bytes-utils 0.1.4, cesu8 1.1.0, chacha20 0.9.1, chacha20poly1305 0.10.1, cmov 0.5.4, concurrent-queue 2.5.0, const-oid 0.10.2, crypto-bigint 0.7.12, crypto-primes 0.7.2, ctutils 0.4.9, dbus 0.9.12, der 0.8.3, ecdsa 0.17.1, ed25519 3.0.0, elliptic-curve 0.14.3, equivalent 1.0.2, event-listener 5.4.2, event-listener-strategy 0.5.4, fastrand 2.5.0, flume 0.11.1, flume 0.12.0, futures-lite 2.6.1, ghash 0.5.1, idna_adapter 1.2.2, indexmap 2.14.2, libappindicator 0.9.0, libappindicator-sys 0.9.0, libdbus-sys 0.2.7, mdns-sd 0.13.11, muda 0.20.0, p256 0.14.0, p384 0.14.0, parking 2.2.1, pem-rfc7468 1.0.0, pin-project-lite 0.2.17, pkcs1 0.8.0, pkcs8 0.11.0, polling 3.11.0, poly1305 0.8.0, polyval 0.6.2, primefield 0.14.0, primeorder 0.14.0, rfc6979 0.6.0, rustc-hash 2.1.3, sec1 0.8.1, serdect 0.4.3, signature 3.0.0, simd_cesu8 1.2.0, spki 0.8.1, utf8_iter 1.0.4, utf8parse 0.2.2, uuid 1.26.1, wnaf 0.14.1, wry 0.57.0, zeroize 1.9.0, zeroize_derive 1.5.0.

**Apache-2.0** (25): aws-config 1.15.0, aws-credential-types 1.4.0, aws-runtime 1.12.0, aws-sdk-s3 1.167.0, aws-sdk-sts 1.135.0, aws-sigv4 1.7.2, aws-smithy-async 1.3.1, aws-smithy-checksums 0.65.3, aws-smithy-eventstream 0.61.7, aws-smithy-http 0.64.4, aws-smithy-http-client 1.6.2, aws-smithy-json 0.65.3, aws-smithy-observability 0.3.2, aws-smithy-query 0.64.1, aws-smithy-runtime 1.17.2, aws-smithy-runtime-api 1.23.1, aws-smithy-runtime-api-macros 1.2.0, aws-smithy-schema 1.4.0, aws-smithy-types 1.10.1, aws-smithy-xml 0.64.3, aws-types 1.8.0, gethostname 1.1.0, openssl 0.10.81, sync_wrapper 1.0.2, tao 0.37.0.

**Unicode-3.0** (18): icu_collections 2.3.0, icu_locale_core 2.3.0, icu_normalizer 2.3.0, icu_normalizer_data 2.3.0, icu_properties 2.3.0, icu_properties_data 2.3.0, icu_provider 2.3.1, litemap 0.8.3, potential_utf 0.1.6, tinystr 0.8.4, writeable 0.6.4, yoke 0.8.3, yoke-derive 0.8.3, zerofrom 0.1.8, zerofrom-derive 0.1.8, zerotrie 0.2.5, zerovec 0.11.8, zerovec-derive 0.11.6.

**Zlib OR Apache-2.0 OR MIT** (17): dispatch2 0.3.1, objc2-app-kit 0.3.2, objc2-cloud-kit 0.3.2, objc2-core-data 0.3.2, objc2-core-foundation 0.3.2, objc2-core-graphics 0.3.2, objc2-core-image 0.3.2, objc2-core-location 0.3.2, objc2-core-text 0.3.2, objc2-exception-helper 0.1.1, objc2-io-surface 0.3.2, objc2-quartz-core 0.3.2, objc2-system-configuration 0.3.2, objc2-ui-kit 0.3.2, objc2-user-notifications 0.3.2, objc2-web-kit 0.3.2, tinyvec 1.13.3.

**Unlicense OR MIT** (7): aho-corasick 1.1.5, byteorder 1.5.0, byteorder-lite 0.1.0, memchr 2.8.3, same-file 1.0.6, walkdir 2.5.0, winapi-util 0.1.11.

**Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT** (5): linux-raw-sys 0.12.1, rustix 1.1.5, wasi 0.11.1+wasi-snapshot-preview1, wasip2 1.0.4+wasi-0.2.12, wit-bindgen 0.57.1.

**MPL-2.0** (5): cssparser 0.37.0, cssparser-macros 0.7.1, dtoa-short 0.3.5, option-ext 0.2.0, selectors 0.38.0.

**BSD-3-Clause** (4): curve25519-dalek 5.1.0, ed25519-dalek 3.0.0, subtle 2.6.1, x25519-dalek 3.0.0.

**ISC** (4): libloading 0.7.4, rustls-webpki 0.103.15, simple_asn1 0.6.4, untrusted 0.9.0.

**Apache-2.0 OR ISC OR MIT** (3): hyper-rustls 0.27.10, rustls 0.23.45, rustls-native-certs 0.8.4.

**BSD-2-Clause OR Apache-2.0 OR MIT** (2): zerocopy 0.8.59, zerocopy-derive 0.8.59.

**BSD-3-Clause OR MIT OR Apache-2.0** (2): num_enum 0.7.6, num_enum_derive 0.7.6.

**MIT OR Apache-2.0 OR LGPL-2.1-or-later** (2): r-efi 5.3.0, r-efi 6.0.0.

**MIT OR Apache-2.0 OR Zlib** (2): lru-slab 0.1.3, raw-window-handle 0.6.2.

**MIT OR Zlib OR Apache-2.0** (2): miniz_oxide 0.8.9, miniz_oxide 0.9.1.

**Zlib** (2): foldhash 0.2.0, zlib-rs 0.6.8.

**(MIT OR Apache-2.0) AND Unicode-3.0** (1): unicode-ident 1.0.26.

**0BSD OR MIT OR Apache-2.0** (1): adler2 2.0.1.

**Apache-2.0  OR  MIT** (1): fnv 1.0.7.

**Apache-2.0 AND ISC** (1): ring 0.17.14.

**Apache-2.0 AND MIT** (1): dpi 0.1.2.

**Apache-2.0 OR BSL-1.0** (1): ryu 1.0.23.

**Apache-2.0 OR BSL-1.0 OR MIT** (1): whoami 2.1.3.

**Apache-2.0 WITH LLVM-exception** (1): target-lexicon 0.12.16.

**CC0-1.0 OR MIT-0 OR Apache-2.0** (1): dunce 1.0.5.

**CDLA-Permissive-2.0** (1): webpki-root-certs 1.0.9.

**ISC AND (Apache-2.0 OR ISC)** (1): aws-lc-rs 1.18.1.

**ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)** (1): aws-lc-sys 0.45.0.

**MIT AND BSD-3-Clause** (1): matchit 0.8.4.

**MIT OR Apache-2.0 OR BSD-1-Clause** (1): fiat-crypto 0.3.0.

**MIT OR BSD-3-Clause** (1): if-addrs 0.13.4.

## Keeping this file current

- **Rust crates:** regenerate the list from `cargo metadata --format-version 1 --locked`: walk the
  resolve graph from the workspace members through dependencies of kind normal or build, and group
  the `license` field of every non-workspace package. Check any new licence expression before
  shipping it. Then regenerate the licence texts that ship with the binaries:
  `cargo about generate about.hbs -o THIRD_PARTY_LICENSES.txt` (`about.toml` lists the accepted
  licences; a crate under any other licence stops the generation). The CLI archive, the service
  image and the desktop packages copy `LICENSE`, this file and `THIRD_PARTY_LICENSES.txt`
  (`scripts/package_apps.py`, `Dockerfile`, `apps/desktop/*/build-*`).
- **The device engine:** after rebuilding it, re-read `deps.onlyBundle` in
  `vendor/extend-engine/tsdown.config.ts` and the licences of those packages; record changes to it
  in `vendor/extend-engine/FORK.md`.
- **Android:** run `python3 tools/notices/generate_notices.py` in `apps/android` after any
  dependency change (it fails on a licence it does not know), and refresh
  `gradle/verification-metadata.xml` as `apps/android/README.md` describes.
- **Node.js:** a new pinned version brings a new `LICENSE`; packaging copies it automatically.

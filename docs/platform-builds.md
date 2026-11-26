# Platform builds

Desktop and mobile share `apps/bridge`. The application ID remains `org.orbit.agent` to preserve existing device credentials and preferences.

## Desktop

Install the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/), Node 24, and Rust, then run:

```sh
npm ci
npm run check
npm run tauri -- build
```

Build on the target OS. macOS requires full Xcode; Windows requires Microsoft C++ Build Tools and WebView2. The manually dispatched `build.yml` workflow produces unsigned Linux, Windows x64, macOS Apple Silicon, and macOS Intel bundles. Hosted workflows run in the private `Browny01/bridge-agents` repository. A workflow definition is not proof of a successful build; check each run before distributing artifacts.

## Android development build

Install Java 21, Android command-line tools, SDK/build tools matching the generated Gradle project, NDK 28.2.13676358, and Rust's `aarch64-linux-android` target. Set `JAVA_HOME`, `ANDROID_HOME`, and `NDK_HOME`.

```sh
npm run tauri -- android init --ci --skip-targets-install
npm run tauri -- icon ../../assets/bridge-icon.png
npm run tauri -- android build --debug --target aarch64 --apk
```

Generated native projects live under `src-tauri/gen` and are ignored. The Android workflow regenerates them using the locked Tauri CLI. APKs are under `gen/android/app/build/outputs/apk`. Debug signing is suitable for personal testing, not Play Store publication. Distribution requires a stable signing key, release build, and device qualification.

## iPhone / iOS

On a Mac with full Xcode and the Tauri iOS prerequisites:

```sh
npm ci
npm run tauri -- ios init
npm run tauri -- icon ../../assets/bridge-icon.png
npm run tauri -- ios dev --open
```

Select your Apple Personal Team and connected iPhone in Xcode. A physical-device app must be provisioned for that device; an unsigned archive is not installable. See [iPhone development](iphone-development.md) for free-account constraints. Release archives use `npm run tauri -- ios build` with an appropriate signing setup.

The `ios.yml` workflow builds and smoke-tests a simulator app, and separately produces an unsigned ARM64 iPhone IPA. The IPA still needs signing and device provisioning before installation. Neither job uses your linked Mac or Apple credentials.

## Current mobile limitations

The first native mobile build is a development port of the shared workspace, not a completed mobile release. Remote Hermes connections require HTTPS and the gateway's authentication. Local Unix gateway discovery is a desktop-only workflow. Current source supports **Remember** using iOS Keychain and storage encrypted by Android Keystore. Older mobile builds require Remember disabled. Device testing of the new credential stores remains pending. Push delivery, mobile lifecycle/reconnection qualification, voice, native sharing/download behavior, and real-device computer gestures remain work to complete. Do not treat responsive browser tests as native iOS/Android qualification.

## Verified packaging — 14 November 2026

- [Desktop build 43554799647](https://github.com/Browny01/bridge-agents/actions/runs/43554799647) passed for Linux x86_64, Windows x64, macOS Apple Silicon, and macOS Intel. Bundles were downloaded and collected in the ignored `artifacts/0.1.0/installers` directory.
- Android ARM64 optimized APK built locally, with Bridge launcher/adaptive assets verified inside the APK. Its development signature passed Android `apksigner` verification (v2/v3); the APK is approximately 30 MiB. This is suitable for personal sideload testing, not store distribution.
- [iOS simulator build 43578527645](https://github.com/Browny01/bridge-agents/actions/runs/43578527645) passed, including Bridge assets applied after generating the native project.
- Physical iPhone provisioning is pending: T3 could see the linked Mac but denied creating its project because the calling thread lacked the required full-access permission. Register the private repository as a project on that Mac, or enable the required T3 access before continuing.

Successful packaging does not establish runtime correctness on physical devices. No paid signing, notarization, App Store, or Play Store release was performed.

## Hosted iPhone verification — 14 November 2026

[Run 43578924230](https://github.com/Browny01/bridge-agents/actions/runs/43578924230) passed both iOS jobs without the linked Mac or Apple credentials:

- Optimized unsigned physical-device IPA: 19 MiB, ARM64 Mach-O executable, `iPhoneOS` platform, minimum iOS 15.0, bundle identifier `org.orbit.agent`. No provisioning profile is embedded. The IPA and its checksum are included in the private draft release.
- Simulator startup: installed, launched, remained alive for 15 seconds, and shut down cleanly. The captured screenshot was inspected and shows the rendered Bridge welcome screen, logo, navigation, connect button, and composer. Evidence is available in the run's `bridge-ios-simulator-launch-evidence` artifact.

This verifies compilation and initial simulator rendering only. Authenticated chat, remote computer control, permissions, suspend/resume, and real-device behavior remain unverified on iOS. Signing and physical iPhone installation remain pending.

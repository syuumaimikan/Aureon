# Aureon native apps

One Tauri v2 project produces the desktop app (Windows, macOS, Linux) and the
Android app, both running the same React workspace as the web build.

## The difference between them is where the backend lives

**Desktop embeds the entire Aureon server in-process.** On launch it binds an
ephemeral port on loopback, waits for the server to answer, and hands the port
to the frontend. There is no second process to start, nothing to configure, and
nothing left running when the window closes — dropping the server handle aborts
it.

An ephemeral port rather than 8080 is deliberate: a fixed port is a crash
whenever anything else already holds it, including a second copy of the app or
a standalone `aureon-api`.

**Android talks to a server you run.** Bundling the model runtime and a
Postgres driver into a phone app would be a large binary doing work a phone
should not be doing, so the mobile build asks for an address on first launch and
remembers it. The address is verified before it is stored — it must answer
`/api/v1/health` *and* identify itself as Aureon, so a typo'd host fails
immediately rather than showing an empty chart.

The frontend does not branch on any of this. It calls one command,
`api_base_url`, and uses whatever comes back.

## Desktop

```bash
npm install --prefix apps/desktop

npm run dev   --prefix apps/desktop    # hot-reloading dev app
npm run build --prefix apps/desktop    # installers
```

`build` produces, on Windows:

```
target/release/aureon-desktop.exe                        portable executable
target/release/bundle/msi/Aureon_0.1.0_x64_en-US.msi     MSI installer
target/release/bundle/nsis/Aureon_0.1.0_x64-setup.exe    NSIS installer
```

macOS and Linux produce `.dmg`, `.deb`, and `.AppImage` from the same command
on those hosts. Windows needs the WebView2 runtime, which ships with Windows 11.

## Android

Needs the Android SDK, an NDK, and a JDK. Point the environment at them:

```bash
export ANDROID_HOME="$LOCALAPPDATA/Android/Sdk"      # Windows
export NDK_HOME="$ANDROID_HOME/ndk/<version>"
export JAVA_HOME="/c/Program Files/Java/jdk-21"
```

Then:

```bash
npm run android:dev   --prefix apps/desktop   # on a device or emulator
npm run android:build --prefix apps/desktop   # release APK
```

The APK lands at:

```
apps/desktop/src-tauri/gen/android/app/build/outputs/apk/universal/release/
```

Release builds are **unsigned**. To publish one, create a keystore and add a
signing config to `gen/android/app/build.gradle.kts` — see
[Tauri's Android signing guide](https://tauri.app/distribute/sign/android/).

The generated Gradle project under `gen/android` is tracked, so the app is
reproducible without re-running `tauri android init`. Its build outputs are not.

### Connecting the phone to your PC

1. Run `cargo run -p aureon-api` on the PC.
2. Find that machine's LAN address (`ipconfig` / `ip addr`).
3. Enter `<address>:8080` in the app.

Both devices must be on the same network. The server binds `0.0.0.0` by
default, so it is reachable from the LAN; set `HOST=127.0.0.1` if you would
rather it were not.

## Icons

All platform icons are generated from the shared logo:

```bash
npm run icons --prefix apps/desktop
```

That reads `assets/aureon-icon.png` and writes every desktop, iOS, and Android
size into `src-tauri/icons/`. The Android launcher icons then need copying into
the generated project:

```bash
cp -r apps/desktop/src-tauri/icons/android/* \
      apps/desktop/src-tauri/gen/android/app/src/main/res/
```

## Layout

```
apps/desktop/
├── package.json           Tauri CLI and build scripts
└── src-tauri/
    ├── Cargo.toml         aureon-api is a desktop-only dependency
    ├── tauri.conf.json    Window, bundle, and frontend settings
    ├── icons/             Generated from assets/aureon-icon.png
    ├── gen/android/       Generated Gradle project (tracked)
    └── src/
        ├── lib.rs         Shared entry point; embeds the server on desktop
        └── main.rs        Desktop binary
```

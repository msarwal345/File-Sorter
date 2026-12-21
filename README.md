# File Sorter

Organizes a folder by moving its files into category folders (Documents, Images,
Videos, ...). It always shows a dry-run preview first, never overwrites anything,
logs every move, and can undo. Works offline; nothing leaves your device.

Built with Tauri 2 (Rust backend) and React + TypeScript + Vite.

## Platforms at a glance

| Platform | What it does | Status |
|---|---|---|
| macOS, Windows, Linux | Full workflow: pick any folder, preview, move, undo | macOS tested by hand; Windows and Linux build and pass tests in CI, not tested by hand |
| Android | Full workflow: pick a folder on the phone or SD card, preview, move, undo | Debug APK built locally; not yet tested on a device |
| iOS / iPadOS | Organizes the app's own folder (visible in the Files app); imports picked files | Runs in the iPhone simulator; device builds need Apple signing |
| Web / PWA (Chrome, Edge) | Copies files into category folders inside a folder you pick; originals stay | Works; no move, no undo |
| Web (Firefox, Safari) | Preview only | Nothing is written |

Why the mobile apps differ: Tauri's dialog plugin (v2.9) offers a folder picker
on desktop only.

- **Android:** File Sorter ships its own small Kotlin plugin
  (`FolderPickerPlugin.kt`). It opens the system folder picker and asks once for
  "All files access" (Android 11+) or the storage permission (Android 7-10), so
  the same Rust engine can move files in the chosen folder.
- **iOS:** there is no equivalent permission, and picked files are copied into the
  app rather than opened in place. So the iOS app sorts a folder it owns. See
  "Known limitations".

## How it works

1. Choose a folder (desktop and Android) or open the File Sorter folder (iOS).
2. The folder is scanned. Hidden files, symlinks, system/temp files and cache
   folders (`node_modules`, `.git`, ...) are skipped by default, and app bundles
   (`.app`, `.photoslibrary`, ...) are never entered.
3. A preview lists every file with its size, date, current location and destination,
   plus counts per category, unknown types and name conflicts. You can untick files
   or whole categories, rename destination folders, pick another destination, and
   turn on year/month or size sub-folders.
4. Organize asks for confirmation, then moves files with live progress and a Stop button.
5. The results page lists anything skipped or failed. Undo is available there and in History.

## Safety model

- **Dry run before any change.** The backend only executes the most recent preview,
  and only the item IDs you selected. The webview cannot send it arbitrary paths.
- **Least privilege.** Rust commands accept only folders granted through the native
  picker this session (or the demo/mobile folder the app created). Protected
  locations (system folders, your whole home folder, `~/Library`, app bundles,
  drive roots) need an extra confirmation.
- **No overwrites.** Moves use `hard_link` + unlink, which fails rather than
  overwriting. Name conflicts follow your policy: *keep both* (`report (1).pdf`,
  checked case-insensitively), *skip*, or *replace*, which needs a second
  confirmation and sets the old file aside in a hidden `.filesorter-replaced` folder
  instead of deleting it.
- **Moves to another disk** copy to a temp file next to the destination, check size
  and checksum, restore the modified/accessed times and permissions, publish the
  file without overwriting, and only then remove the original. If restoring
  metadata fails, the report says so instead of claiming it worked.
- **Journal.** Each operation writes an append-only JSON-lines log (`fsync` after
  every line) in the app data folder. A torn last line from a crash is ignored.
- **Crash recovery.** On startup, unfinished moves are completed or rolled back.
  Recovery deletes only its own temp files, or a duplicate link/identical copy of
  a file that still exists at its original path.
- **Undo** moves files back without overwriting. It refuses files that changed
  after sorting, and reports files that have since gone missing. If another file
  now has the original name, you can choose "Restore with a new name". It removes
  only folders the operation created, and only if they are empty.
- **Privacy.** No network calls, accounts or telemetry. Logs print counts and
  operation IDs, not file paths.

## Categories

Defaults live in [`shared/default-categories.json`](shared/default-categories.json),
which both the Rust backend and the browser build read. Each extension maps to
exactly one category. Matching is case-insensitive and uses the last extension
(`backup.tar.gz` -> `.gz` -> Archives). Where an extension could fit two
categories, the defaults pick:

- `.dmg`, `.img`, `.iso` -> Disk Images (not Executables)
- `.epub` -> Documents; `.mobi`, `.azw`, `.azw3` -> Ebooks
- `.svg` -> Images (not Code); `.json`, `.xml` -> Code; `.key` -> Presentations

Anything unrecognized goes to **Other**. In Settings you can rename categories,
edit extensions, and add or remove categories. If you list an extension twice,
the category higher in the list wins and you get a warning. Classification never
reads file contents. A MIME hint is used only for files with no known extension,
and only on platforms that provide one.

## Development

Prerequisites:

- Node.js 20.19+ and npm
- Rust (stable) via rustup
- Platform tools from <https://v2.tauri.app/start/prerequisites/>:
  - macOS: Xcode Command Line Tools (full Xcode for iOS)
  - Windows: Microsoft C++ Build Tools and WebView2 (preinstalled on Windows 10/11)
  - Linux (Debian/Ubuntu): `libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev`

```sh
npm install
npm run tauri dev        # desktop app with hot reload
npm run dev              # browser-only UI at http://localhost:1420
```

Checks:

```sh
npm run typecheck
npm run lint
npm run test:rust        # cargo test: unit + integration tests, plus a full IPC workflow test
cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml
```

`src-tauri/src/ipc_tests.rs` drives the real commands through Tauri's mock
runtime, sending the same JSON the frontend sends: demo folder, scan, preview,
organize, history and undo. It fails if the TypeScript contract and the Rust
commands drift apart, and it uses a temp folder, never your real app data.

### Demo mode

On the home screen, **Try it on a demo folder** creates a temp folder
(`$TMPDIR/file-sorter-demo-<timestamp>`) with about 30 sample files across every
category. It includes one pre-existing `Documents/notes.txt` so you can see
conflict handling. Only that folder is touched.

## Building

Each desktop bundle must be built on its own OS. The CI workflow
(`.github/workflows/build.yml`) does this on GitHub-hosted runners.

| Target | Build on | Command | Output |
|---|---|---|---|
| macOS `.app` / `.dmg` | macOS | `npx tauri build` | `src-tauri/target/release/bundle/macos`, `.../dmg` |
| Windows `.msi` / `.exe` | Windows | `npx tauri build` | `src-tauri/target/release/bundle/msi`, `.../nsis` |
| Linux `.deb` / `.rpm` / `.AppImage` | Linux | `npx tauri build` | `src-tauri/target/release/bundle/*` |
| Web / PWA | any | `npm run build` | `dist/` (serve over HTTPS) |
| Android APK/AAB | macOS, Linux or Windows | see below | `src-tauri/gen/android/app/build/outputs/` |
| iOS | macOS with Xcode only | see below | Xcode build products |

Release builds for distribution still need code signing, which this repo does not
set up: Apple Developer ID plus notarization for macOS, a code-signing
certificate for Windows, and an upload key for Android.

### Android

Needs JDK 17, the Android SDK, NDK 28 and Rust Android targets:

```sh
export JAVA_HOME=/opt/homebrew/opt/openjdk@17           # or your JDK 17
export ANDROID_HOME="$HOME/Library/Android/sdk"
export NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android

npx tauri android dev                                    # run on a device/emulator
npx tauri android build --apk --debug --target aarch64   # debug APK
```

Release APK (about 6.5 MB, versus about 146 MB for a debug build with symbols):

```sh
npx tauri android build --apk --target aarch64
# -> src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk

BT="$ANDROID_HOME/build-tools/36.1.0"
"$BT/zipalign" -f -p 4 app-universal-release-unsigned.apk aligned.apk
"$BT/apksigner" sign --ks /path/to/file-sorter-release.jks --ks-key-alias file-sorter \
  --out File-Sorter-arm64.apk aligned.apk
"$BT/apksigner" verify --print-certs File-Sorter-arm64.apk
```

Keep the keystore and its password out of the repo, and back them up: every
future update must be signed with the same key, or Android refuses to install
it over the old version. A debug build and a release build are signed with
different keys, so switching between them requires uninstalling first.

**Choose folder** uses the system folder picker. Picked folders are converted to
real paths such as `/storage/emulated/0/Download`. Folders on cloud providers
(Google Drive and similar) are refused with a message, because they have no file
path. The whole device storage and `Android/` (other apps' data) count as
protected locations.

Permissions in `src-tauri/gen/android/app/src/main/AndroidManifest.xml`:

- `MANAGE_EXTERNAL_STORAGE` for Android 11+. The user grants it on a system
  settings screen the first time they choose a folder.
- `WRITE_EXTERNAL_STORAGE` (up to Android 10) and `READ_EXTERNAL_STORAGE` (up to
  Android 12), plus `requestLegacyExternalStorage` for Android 10.

Google Play only allows "All files access" for apps whose core purpose needs it,
such as file managers, and requires a declaration form. Sideloaded builds are
not affected.

Android shared storage has no hard links, so same-disk moves there use a checked
rename, which also preserves metadata.

### iOS

Needs macOS, Xcode and the iOS Rust targets:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
npx tauri ios build --target aarch64-sim --debug   # simulator
npx tauri ios dev                                  # simulator or device
```

Device builds need a development team. Set `bundle > iOS > developmentTeam` in
`src-tauri/tauri.conf.json` or the `APPLE_DEVELOPMENT_TEAM` environment variable.
`UIFileSharingEnabled` and `LSSupportsOpeningDocumentsInPlace` are set in
`src-tauri/gen/apple/project.yml` and `Info.plist`, so the app's folder appears in
Files under On My iPhone > File Sorter.

## Project layout

```
shared/default-categories.json     single source of truth for categories
src/                               React UI
  types/api.ts                     typed command contract (mirrors Rust serde types)
  services/tauriBackend.ts         native adapter (invoke + progress events)
  services/webBackend.ts           browser adapter (File System Access API / preview-only)
  services/classify.ts             TS classifier for the browser build
  features/{scan,organize,history,settings}/
src-tauri/src/
  classifier/                      extension -> category
  filesystem/{paths,mover,scanner}.rs   path validation, no-overwrite move, streaming scan
  planner/                         dry run, conflicts, date/size sub-folders
  operations/{execute,undo}.rs     execution, undo, crash recovery (+ integration tests)
  journal/                         append-only operation log
  commands/                        Tauri commands, granted-folder checks
  demo.rs                          demo folder generator
src-tauri/capabilities/default.json   core + dialog permissions only; no fs plugin
```

## Known limitations

- **iOS does not sort arbitrary folders.** It organizes the app's own folder.
  Sorting a user-chosen folder in place would need a native plugin that uses
  security-scoped bookmarks.
- **Android needs "All files access"** for folder sorting, and cannot sort
  folders on cloud storage providers.
- **Filesystems without hard links** (Android shared storage, FAT/exFAT, some
  network shares) use check-then-rename: for same-disk moves, and for the final
  step of a cross-disk copy. A file created at that exact name in the gap between
  the check and the rename could in theory be replaced.
- **Copy verification** compares size plus a 64-bit SipHash of the contents. This
  detects corruption, but it is not a cryptographic hash.
- **Scan results are held in memory** (paths and sizes only, never contents). The
  scan streams progress and can be cancelled, but folders with millions of files
  use a proportional amount of RAM. The file table renders 200 rows at a time.
- **Browser mode** cannot move, delete or undo, and does not keep modified dates
  on the copies.
- **Bundle identifier** `com.filesorter.app` ends in `.app`, which Tauri warns
  about on macOS. Change it before publishing; this regenerates the mobile
  projects.
- The Windows and Linux apps build and pass tests in CI, but nobody has run them
  by hand. The Android folder picker has not been tested on a device yet.

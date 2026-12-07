# Windows Installer and One-Command Build Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `build.cmd` makes `dist\blaze-setup-<version>.exe`, a per-user Inno Setup installer for Blaze with the bolt icon and a "close Blaze first" check.

**Architecture:** A committed `assets/blaze.ico` (drawn from `logo.rs`, guarded by a test) is built into `blaze.exe` by a `build.rs` on Windows targets. Blaze holds a named mutex while it runs; the Inno script's `AppMutex` uses it to ask the owner to close Blaze. `build.ps1` (launched by `build.cmd`) builds the release exe, then compiles the Inno script with the version from `cargo metadata`.

**Tech Stack:** Rust 2024 (eframe/egui 0.38, `image` 0.25 with `ico`+`png`), `winresource` 0.1 (build dependency), `windows-sys` 0.61, Inno Setup 6 (`ISCC.exe`), Windows PowerShell 5.1.

**Spec:** `docs/superpowers/specs/2026-12-07-windows-installer-design.md`

## Global Constraints

- Done means: `cargo test --workspace` green; `cargo clippy --workspace --all-targets -- -D warnings` clean for the host, `--target x86_64-unknown-linux-gnu` and `--target aarch64-apple-darwin`; `cargo fmt --all -- --check` clean.
- Per-user install, no admin prompt (`PrivilegesRequired=lowest`), into `%LOCALAPPDATA%\Programs\Blaze` (`{autopf}\Blaze`).
- One Start menu entry "Blaze". No desktop shortcut, no PATH change, no file associations.
- Uninstall removes the program and the Start menu entry and never touches `%APPDATA%\blaze`.
- Setup and uninstall never close Blaze: `CloseApplications=no`; `AppMutex` asks the owner to close it.
- Version comes from the workspace `version` in `Cargo.toml` (now `0.1.0`); setup file name `blaze-setup-<version>.exe` in `dist\` (git-ignored).
- App ID (fixed, so updates replace the old install): `{563A3494-C887-443B-8B02-584461EB1BA0}`. Mutex name: `Blaze.Running`.
- No signing, no GitHub Actions changes. Blaze still writes only its own `config.toml`.
- The repo is public: no publisher name, local paths or other private data in committed files. Commits carry no Claude attribution.
- The repo may live in a folder whose path has spaces (the dev machine's does): every path in the scripts is quoted.

## Review Focus

1. A repo path with spaces: `build.cmd`, `build.ps1` and `ISCC` must work from a folder like `C:\My Code\Blaze IDE`. Check: Task 4 runs everything from the dev machine's checkout, whose path has spaces.
2. A failed `cargo build` must stop the script before `ISCC` runs, or the setup would quietly package an old `blaze.exe`. Check: Task 4 Step 4 (forced cargo failure → non-zero exit, no setup file).
3. Blaze must hold its mutex for its whole run (a `let _ = ...` would drop it at once), so setup refuses while Blaze is open. Check: Task 4 Step 6 runs the real release exe and setup must refuse.
4. Windows' default script policy blocks `.ps1` files in a normal terminal. Check: Task 4 runs `build.cmd` through `cmd /c`, which must bypass the policy for this one run only.
5. The preview helper (`blaze --preview-helper`, the same exe) must not take the mutex, or setup would refuse after Blaze closes. Check: Task 3 marks only after the helper check in `main`.

---

### Task 1: The icon file, drawn from the logo

**Files:**
- Modify: `crates/blaze/src/logo.rs` (test module)
- Create: `assets/blaze.ico` (generated)

**Interfaces:**
- Produces: `assets/blaze.ico` with PNG frames at 16, 20, 24, 32, 40, 48, 64 and 256 px, each exactly `logo::icon(size)`.

- [ ] **Step 1: Write the failing test** in `logo.rs`'s tests

```rust
/// Frame sizes in assets/blaze.ico.
const ICON_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

#[test]
fn the_committed_icon_matches_the_logo() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/blaze.ico");
    if std::env::var_os("BLAZE_WRITE_ICON").is_some() {
        std::fs::write(path, ico_bytes()).unwrap();
    }
    let bytes = std::fs::read(path).expect("assets/blaze.ico (make it with BLAZE_WRITE_ICON=1)");
    let frames = ico_frames(&bytes); // (size, RGBA) per frame, PNG-decoded
    let sizes: Vec<u32> = frames.iter().map(|(s, _)| *s).collect();
    assert_eq!(sizes, ICON_SIZES);
    for (size, rgba) in frames {
        assert!(rgba == icon(size).rgba, "the {size} px frame differs from the logo");
    }
}
```

Test helpers in the same module: `fn ico_bytes() -> Vec<u8>` encodes `icon(size)` for each size with `image::codecs::ico::{IcoEncoder, IcoFrame::as_png}`; `fn ico_frames(bytes: &[u8]) -> Vec<(u32, Vec<u8>)>` reads the ICO directory (6-byte header, 16-byte entries: width byte with 0 meaning 256, data size u32 LE at +8, offset u32 LE at +12) and decodes each frame with `image::load_from_memory_with_format(.., ImageFormat::Png)?.to_rgba8()`.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p blaze the_committed_icon_matches_the_logo`
Expected: FAIL, the file is missing.

- [ ] **Step 3: Generate the file**

Run: `BLAZE_WRITE_ICON=1 cargo test -p blaze the_committed_icon_matches_the_logo`
Expected: PASS, and `assets/blaze.ico` exists (a few tens of KB).

- [ ] **Step 4: Run it without the variable**

Run: `cargo test -p blaze the_committed_icon_matches_the_logo`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/logo.rs assets/blaze.ico
git commit -m "Icon: assets/blaze.ico drawn from the logo, kept in step by a test"
```

---

### Task 2: The icon inside blaze.exe

**Files:**
- Create: `crates/blaze/build.rs`, `crates/blaze/tests/exe_icon.rs`
- Modify: `Cargo.toml` (`[workspace.dependencies]`: `winresource = "0.1"`), `crates/blaze/Cargo.toml` (`[build-dependencies] winresource.workspace = true`; `[target.'cfg(windows)'.dev-dependencies] windows-sys` with the features `ExtractIconExW` needs)

**Interfaces:**
- Consumes: `assets/blaze.ico` (Task 1).
- Produces: `blaze.exe` built for Windows carries the icon as its first icon resource (used by Explorer, the Start menu shortcut and the uninstall entry).

- [ ] **Step 1: Write the failing test** `crates/blaze/tests/exe_icon.rs`

```rust
#![cfg(windows)]

#[test]
fn the_exe_carries_the_blaze_icon() {
    // ExtractIconExW with index -1 returns how many icons the file holds.
    let count = icons_in(env!("CARGO_BIN_EXE_blaze"));
    assert!(count >= 1, "blaze.exe has no icon resource");
}
```

`icons_in(path: &str) -> u32` converts the path to a NUL-terminated UTF-16 string and calls `ExtractIconExW(path, -1, null_mut(), null_mut(), 0)`.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p blaze --test exe_icon`
Expected: FAIL, "blaze.exe has no icon resource".

- [ ] **Step 3: Implement `crates/blaze/build.rs`**

Only when `CARGO_CFG_TARGET_OS` is `windows`: `winresource::WindowsResource::new()`, `set_icon("../../assets/blaze.ico")`, `compile()` (panic with a clear message on error). Print `cargo:rerun-if-changed=../../assets/blaze.ico` and `cargo:rerun-if-changed=build.rs`. Other targets do nothing, so the Linux and macOS clippy runs are unaffected.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze --test exe_icon`, then the Global Constraints checks (all three clippy targets).
Expected: PASS; clippy clean on all three.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/blaze/Cargo.toml crates/blaze/build.rs crates/blaze/tests/exe_icon.rs
git commit -m "Icon: build the bolt icon into blaze.exe on Windows"
```

---

### Task 3: Blaze marks itself as running

**Files:**
- Create: `crates/blaze/src/running.rs`
- Modify: `crates/blaze/src/main.rs` (module list, `main`), `crates/blaze/Cargo.toml` (windows-sys features for `CreateMutexW`/`OpenMutexW`/`CloseHandle`)

**Interfaces:**
- Produces:
  - `pub const MUTEX_NAME: &str = "Blaze.Running";`
  - `pub struct RunningMark` (closes its handle on drop; an empty struct off Windows);
  - `pub fn mark(name: &str) -> Option<RunningMark>`: creates the named mutex (not owned); `None` if Windows refuses. Off Windows: always `Some`.

- [ ] **Step 1: Write the failing test** in `running.rs`

```rust
#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_seen_until_it_is_dropped() {
        let name = format!("Blaze.Test.{}", std::process::id());
        assert!(!is_marked(&name));
        let held = mark(&name).expect("mutex created");
        assert!(is_marked(&name));
        drop(held);
        assert!(!is_marked(&name));
    }
}
```

`is_marked(name) -> bool` (test helper) opens the mutex with `OpenMutexW(SYNCHRONIZE, 0, name)` and closes it again; true if the open worked.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p blaze running::`
Expected: compile error (`mark` missing); with a stub that returns `Some(RunningMark)` without creating anything, FAIL at the second assertion.

- [ ] **Step 3: Implement** `mark` and `RunningMark` with `CreateMutexW(null, 0, name)`. In `main`, right after the preview-helper check and before anything else: `let _running = running::mark(running::MUTEX_NAME);`. The binding lives to the end of `main`. Never `let _ =`, which drops at once. A `None` is logged with `log::warn!` and Blaze carries on.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/running.rs crates/blaze/src/main.rs crates/blaze/Cargo.toml Cargo.lock
git commit -m "Blaze marks itself as running so the installer can ask to close it"
```

---

### Task 4: The Inno Setup script and the one-command build

**Files:**
- Create: `installer/blaze.iss`, `build.ps1`, `build.cmd`
- Modify: `.gitignore` (`/dist`), `README.md` ("Install on Windows" section, after "Download")

**Interfaces:**
- Consumes: `target\release\blaze.exe` with its icon (Task 2) and mutex (Task 3); `assets\blaze.ico` (Task 1).
- Produces: `dist\blaze-setup-<version>.exe`.

- [ ] **Step 1: `installer/blaze.iss`**
  - The version comes in as `/DAppVersion=...`. The script stops with `#error` if it's missing.
  - `[Setup]`:
    - `AppId={{563A3494-C887-443B-8B02-584461EB1BA0}`, `AppName=Blaze`, `AppVersion={#AppVersion}`;
    - `DefaultDirName={autopf}\Blaze`, `DisableDirPage=yes`, `DisableProgramGroupPage=yes`;
    - `PrivilegesRequired=lowest`, `ArchitecturesAllowed=x64compatible`, `ArchitecturesInstallIn64BitMode=x64compatible`;
    - `AppMutex=Blaze.Running`, `CloseApplications=no`;
    - `OutputDir=..\dist`, `OutputBaseFilename=blaze-setup-{#AppVersion}`;
    - `SetupIconFile=..\assets\blaze.ico`, `UninstallDisplayIcon={app}\blaze.exe`, `UninstallDisplayName=Blaze`;
    - `WizardStyle=modern`, `Compression=lzma2`, `SolidCompression=yes`;
    - no `AppPublisher`.
  - `[Files]`: `..\target\release\blaze.exe` to `{app}` (`ignoreversion`).
  - `[Icons]`: `{autoprograms}\Blaze` → `{app}\blaze.exe`.
  - `[Run]`: a "Launch Blaze" checkbox on the last page (`nowait postinstall skipifsilent`).
  - No `[UninstallDelete]` and no `[Registry]` sections.

- [ ] **Step 2: `build.ps1` and `build.cmd`**
  - `build.ps1` must run on PowerShell 5.1: no `&&`, `??` or ternaries.
  - It runs `$ErrorActionPreference = 'Stop'` and works from `$PSScriptRoot`.
  - It reads the `blaze` package's version from `cargo metadata --no-deps --format-version 1`.
  - It runs `cargo build --release -p blaze` and throws if `$LASTEXITCODE` is not 0.
  - It finds `ISCC.exe` in this order:
    1. on PATH;
    2. `${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe`;
    3. `$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe`.

    If none exists, it throws "Inno Setup 6 not found. Install it from https://jrsoftware.org/isinfo.php".
  - It runs `& $iscc /Qp "/DAppVersion=$version" "installer\blaze.iss"` and checks `$LASTEXITCODE`.
  - It prints the full path of the setup file.
  - `build.cmd` is one line plus `@echo off`: `powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build.ps1" %*`, then `exit /b %ERRORLEVEL%`.

- [ ] **Step 3: Build**

Run: delete `dist\`, then `cmd /c build.cmd` from the repo root.
Expected: exit code 0, and `dist\blaze-setup-0.1.0.exe` exists.

- [ ] **Step 4: A failed cargo build stops the script**

Run: delete `dist\`, set `CARGO_BUILD_TARGET=no-such-target` for this one run, `cmd /c build.cmd`.
Expected: non-zero exit code and no `dist\blaze-setup-*.exe`. Unset the variable afterwards.

- [ ] **Step 5: Silent install and uninstall**
  1. Run `dist\blaze-setup-0.1.0.exe /VERYSILENT /SUPPRESSMSGBOXES /CURRENTUSER /NORESTART /DIR="<temp>\Blaze"` and wait for it to exit.
     Expected:
     - exit code 0;
     - `<temp>\Blaze\blaze.exe` exists and holds at least 1 icon (`ExtractIconEx`);
     - `$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Blaze.lnk` exists;
     - `HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{563A3494-C887-443B-8B02-584461EB1BA0}_is1` exists.
  2. Put a marker file in `$env:APPDATA\blaze\`, noting whether that folder already existed.
  3. Run `<temp>\Blaze\unins000.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`. The uninstaller hands off to a copy of itself, so poll for up to 60 s until `blaze.exe` is gone.
     Expected:
     - the `.lnk` and the registry key are gone;
     - the marker file is still there.
  4. Delete the marker file, and the folder too if this step created it.

- [ ] **Step 6: Setup refuses while Blaze runs**
  1. Start `target\release\blaze.exe` with a temp `BLAZE_CONFIG` and a temp `CLAUDE_CONFIG_DIR`, and wait 3 s.
  2. Run the setup as in Step 5 into a second temp folder, with a 90 s timeout.
  3. Stop Blaze and delete the temp folders.

  Expected: setup exits non-zero and installs nothing (no `blaze.exe` in the second folder, no `.lnk`). If it hangs past the timeout, stop it and treat that as a failure to investigate.

- [ ] **Step 7: README, .gitignore and the Done checks**
  - `.gitignore` gets `/dist`.
  - README gets an "Install on Windows" section:
    - needs Rust and Inno Setup 6;
    - run `build.cmd`, which writes `dist\blaze-setup-<version>.exe`;
    - setup installs for you only, with no admin prompt;
    - close Blaze before updating or uninstalling;
    - uninstalling keeps your settings.
  - Run the Global Constraints checks.

  Expected: all green.

- [ ] **Step 8: Commit**

```bash
git add installer/blaze.iss build.ps1 build.cmd .gitignore README.md
git commit -m "Installer: per-user Inno Setup script and build.cmd that builds it"
```

**Owner's hand-check list** (from the spec):
- Run the setup, then confirm the Start menu entry and the icon.
- Run the setup while Blaze is open: it should say "Blaze is running".
- Update over an old install.
- Uninstall: your settings should stay.

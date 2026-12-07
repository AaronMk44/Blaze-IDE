# Windows installer and one-command build — design

Status: approved by the owner (2026-12-07).

## Why

The owner wants to install Blaze on their own Windows PCs like any other app, instead of
copying `blaze.exe` around, and to make a new setup file with one command. It is for the
owner only: no public release, no signing, no GitHub Actions (CI stays manual-only).

## What the owner gets

- `.\build.ps1` in the repo root. It builds the release `blaze.exe`, then the setup file
  `dist\blaze-setup-<version>.exe` (version from `Cargo.toml`, now 0.1.0). It stops with a
  clear message if a step fails or Inno Setup isn't found.
- The setup file installs Blaze for the current user only: no admin prompt, into the user's
  Programs folder (`%LOCALAPPDATA%\Programs\Blaze`).
- One "Blaze" entry in the Start menu. No desktop shortcut, no PATH change, no file
  associations (owner's choices: Start menu only, keep it minimal).
- Blaze's bolt icon on `blaze.exe` itself, so the Start menu, Explorer, taskbar pins and the
  setup file all show it (owner's choice).
- Uninstall from Windows' "Installed apps" removes the program and the Start menu entry.
  It keeps the settings in `%APPDATA%\blaze\config.toml` (Claude's call: reinstalling
  keeps your projects).
- If Blaze is open when setup or uninstall runs, it says Blaze is running and asks the owner
  to close it, then continue. It never closes Blaze itself, because that would end running
  Claude sessions (owner's choice).
- Running a newer setup over an older install updates it in place.

## Goals, non-goals, anti-goals

- Goals: one command to a setup file; a normal per-user install; the real icon.
- Non-goals: code signing, auto-update, MSI, installing for all users, macOS/Linux packages,
  changing the GitHub workflows.
- Anti-goals (a failure even if it "works"):
  - setup ending running Claude sessions without the owner choosing to;
  - an admin prompt;
  - uninstall deleting the owner's settings;
  - Blaze writing anywhere new (it still writes only its own `config.toml`).

## Approaches considered (Claude's picks; the owner left the how to Claude)

- **Installer tool:** Inno Setup 6 (picked): one per-user setup `.exe`, simple script.
  WiX makes an MSI with far more ceremony for nothing gained here.
- **Icon:** a `blaze.ico` made once from `logo.rs`'s bolt and committed, kept in step by a
  test, and built into the exe by a small `build.rs` (picked). Drawing it in `build.rs` on
  every build would need egui as a build dependency: slower builds, nothing gained.
- **Build command:** a PowerShell script (picked): nothing to install, and the job is
  Windows-only. A Rust `xtask` tool would be more code for the same result.
- **"Close Blaze first":** Blaze creates a named mutex while it runs, and Inno's built-in
  `AppMutex` check asks the owner to close it (picked). A setup script that scans running
  processes would be more code and easier to break.

## How it's built

- `assets/blaze.ico`: frames at 16, 20, 24, 32, 40, 48, 64 and 256 px from `logo::icon`.
  A test compares the committed file with what `logo::icon` draws now, and rewrites it when
  run with an opt-in environment variable, so the file can't quietly drift from the logo.
- `crates/blaze/build.rs`: on Windows targets only, builds `assets/blaze.ico` into the exe
  as its icon resource, using a small resource crate as a build dependency. Building for
  Linux or macOS (the cross-target clippy checks) is unaffected.
- Blaze, on Windows, creates the named mutex at start and holds it until it exits. Nothing
  else changes in the app.
- `installer/blaze.iss`: Inno Setup script. Per-user (`PrivilegesRequired=lowest`), fixed
  app ID so updates replace the old install, `AppMutex` set to Blaze's mutex, Inno's
  "close applications" page off, Start menu shortcut, setup and uninstall icons, x64 only.
- `build.ps1`: reads the version with `cargo metadata`, runs `cargo build --release -p blaze`,
  finds `ISCC.exe` (on PATH, else the default Inno Setup 6 folder), compiles the script with
  the version, and prints where the setup file is. `dist/` is git-ignored.
- README: a short "Install on Windows" section: run `.\build.ps1`, then the setup file.

## Checks

- Tests: the icon file matches the logo.
- The build: `.\build.ps1` runs from a clean `dist\`, and the setup file appears.
- A silent install into a temp folder (`/VERYSILENT /CURRENTUSER /DIR=...`), checking that
  `blaze.exe` is there and carries the icon, then a silent uninstall that leaves the
  settings file alone. While it runs, a Blaze entry briefly appears in the Start menu and
  "Installed apps", and the uninstall removes it.
- The owner checks by hand: install, the Start menu entry and icon, the "Blaze is running"
  prompt, an update over an old install, and uninstall keeping the settings.

## Left to the builder

- The exact resource crate, the mutex name and the app ID.
- Wording of the setup pages beyond Inno's defaults.

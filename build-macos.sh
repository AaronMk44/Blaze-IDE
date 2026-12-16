#!/usr/bin/env bash
# Builds Blaze.app for macOS and packs it into dist/blaze-<version>-macos-<arch>.dmg.
# Run it on a Mac:  bash build-macos.sh            (Apple silicon)
#                   bash build-macos.sh x86_64-apple-darwin   (Intel)
# Needs Rust (cargo) and the Xcode command line tools. The app is signed ad hoc (no Apple
# developer account), so macOS asks before the first start of a downloaded copy.

set -euo pipefail
cd "$(dirname "$0")"

target="${1:-aarch64-apple-darwin}"
case "$target" in
    aarch64-apple-darwin) arch=arm64 ;;
    x86_64-apple-darwin) arch=x64 ;;
    *) echo "unknown target: $target (use aarch64-apple-darwin or x86_64-apple-darwin)" >&2; exit 1 ;;
esac

if [[ "$(uname -s)" != Darwin ]]; then
    echo "Blaze.app can only be built on macOS (it links against Apple's frameworks)." >&2
    exit 1
fi
command -v cargo >/dev/null || { echo "cargo not found. Install Rust from https://rustup.rs" >&2; exit 1; }

# `cargo pkgid` ends in "#0.2.0" or "#blaze@0.2.0".
pkgid="$(cargo pkgid -p blaze)"
version="${pkgid##*[#@]}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+ ]] || { echo "could not read the blaze version from: $pkgid" >&2; exit 1; }
echo "Building Blaze $version for $target"

if command -v rustup >/dev/null; then
    rustup target add "$target"
fi
cargo build --release --locked -p blaze --target "$target"

release="${CARGO_TARGET_DIR:-target}/$target/release"
exe="$release/blaze"
[[ -x "$exe" ]] || { echo "cargo build finished but $exe is missing" >&2; exit 1; }

# The app is put together next to the binary, so dist/ holds only the file to hand out.
staging="$release/bundle"
app="$staging/Blaze.app"
rm -rf "$staging"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$exe" "$app/Contents/MacOS/blaze"
cp assets/blaze.icns "$app/Contents/Resources/blaze.icns"
sed "s/__VERSION__/$version/g" installer/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null

# Apple silicon runs only signed code. An ad hoc signature needs no certificate.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

# The disk image shows the app next to a link to Applications, to drag one onto the other.
ln -s /Applications "$staging/Applications"
mkdir -p dist
dmg="dist/blaze-$version-macos-$arch.dmg"
rm -f "$dmg"
# hdiutil sometimes fails with "Resource busy" on a busy machine; a second try works.
for attempt in 1 2 3; do
    if hdiutil create -volname Blaze -srcfolder "$staging" -format UDZO -ov "$dmg"; then
        break
    fi
    [[ $attempt -lt 3 ]] || { echo "hdiutil could not make $dmg" >&2; exit 1; }
    sleep 3
done

echo
echo "App:        $app"
echo "Disk image: $dmg"

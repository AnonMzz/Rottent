#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/build-worker.sh
scripts/build-session.sh
python3 scripts/guest.py
# Use the same art for the in-process Dock override and the bundle.
sips -s format png -Z 1024 assets/art/logo.svg --out assets/art/dock.png >/dev/null
mode=${1:-release}
if [[ "$mode" == "release" ]]; then cargo build --locked --release; else cargo build --locked; fi
mkdir -p dist
stage=$(mktemp -d "$PWD/target/build-macos.XXXXXX")
bundle="$stage/Rottent.app"
mkdir -p "$bundle/Contents/"{MacOS,Resources} target/Rottent.iconset
mkdir -p "$bundle/Contents/Resources/Session"
cp target/native/{Image,guest.gz,RottentSession,RottentDirect,RottentUpdater} "$bundle/Contents/Resources/Session/"
cp "target/$mode/rottent" "$bundle/Contents/MacOS/Rottent"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""
        if [[ $scale == 2 ]]; then suffix="@2x"; fi
        sips -s format png -Z "$((size*scale))" assets/art/logo.svg --out "target/Rottent.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil -c icns target/Rottent.iconset -o "$bundle/Contents/Resources/Moka.icns"
cp scripts/Info.plist "$bundle/Contents/Info.plist"
bash scripts/videolan/macos.sh "$bundle/Contents/Resources/VideoLAN"
codesign --force --sign - "$bundle"
codesign --verify --strict "$bundle"

# Install by renaming the new bundle, never truncate a running executable.
mkdir -p dist/Rottent.app
if [[ -d dist/Rottent.app/Contents ]]; then mv dist/Rottent.app/Contents "$stage/previous"; fi
mv "$bundle/Contents" dist/Rottent.app/Contents
touch dist/Rottent.app

#!/bin/bash
# Called from the project root by package.sh.
set -euo pipefail
dest=$1
image=target/native/vlc-3.0.24-arm64.dmg
if [[ ! -f "$image" ]]; then
    curl -fsSL --retry 3 "https://download.videolan.org/pub/videolan/vlc/3.0.24/macosx/$(basename "$image")" -o "$image.part"
    mv "$image.part" "$image"
fi
echo "64a89d93cdd30b0e97131743e246373db82d6826ea882d265d46d74b136da2b7  $image" | shasum -a 256 -c -
mount=$(mktemp -d "$PWD/target/native/vlc.XXXXXXXX")
hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$image" >/dev/null
trap 'hdiutil detach "$mount" >/dev/null; rmdir "$mount" 2>/dev/null || true' EXIT
src="$mount/VLC.app/Contents/MacOS"
mkdir -p "$dest"
cp -pR "$src/lib" "$src/plugins" "$dest/"
cp scripts/videolan/*.txt "$dest/"
# The index contains file sizes and modification times. Preserve both when
# copying the modules and creating the zip.
tool="$PWD/target/native/vlc-cache-gen"
clang -Wall -Wextra -Werror scripts/videolan/cache.c -o "$tool"
(cd "$dest" && VLC_PLUGIN_PATH="$PWD/plugins" "$tool" && test -s plugins/plugins.dat)

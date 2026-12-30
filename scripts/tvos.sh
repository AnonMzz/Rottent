#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
dest="$PWD/target/rottent-tv"
mkdir -p "$dest"
archive="$dest/TVVLCKit.tar.xz"
if [[ ! -d "$dest/TVVLCKit-binary/TVVLCKit.xcframework" ]]; then
    if [[ ! -f "$archive" ]]; then
        curl -fLSs --retry 3 'https://download.videolan.org/pub/cocoapods/prod/TVVLCKit-3.7.3-319ed2c0-79128878.tar.xz' -o "$archive.part"
        mv "$archive.part" "$archive"
    fi
    echo "b5f90c226ed54d9dc1c03901c60dc7749b74a53caace2c3047e4c0b7a063e46c  $archive" | shasum -a 256 -c -
    tar -C "$dest" -xf "$archive" TVVLCKit-binary/TVVLCKit.xcframework TVVLCKit-binary/COPYING.txt
fi
if [[ ! -f tvOS/Resources/Assets.xcassets/Moka.imageset/Moka.png ]]; then swift tvOS/Brand.swift; fi
xcodegen generate --spec tvOS/project.yml
args=(-project tvOS/RottentTV.xcodeproj -scheme RottentTV -derivedDataPath "$dest/Build")
case "${1:-sim}" in
    sim) xcodebuild "${args[@]}" -destination 'generic/platform=tvOS Simulator' -configuration Debug ARCHS=arm64 ONLY_ACTIVE_ARCH=NO build ;;
    archive|upload)
        : "${TEAM_ID:?Indique ton identifiant Apple Developer dans TEAM_ID}"
        out="$dest/RottentTV.xcarchive"
        xcodebuild "${args[@]}" -destination 'generic/platform=tvOS' -configuration Release -archivePath "$out" DEVELOPMENT_TEAM="$TEAM_ID" CURRENT_PROJECT_VERSION="${BUILD_NUMBER:-$(date +%y%m%d%H%M)}" CODE_SIGNING_ALLOWED=NO archive
        plist="$dest/Options.plist"
        cp tvOS/TestFlight.plist "$plist"
        plutil -insert teamID -string "$TEAM_ID" "$plist"
        if [[ "$1" == archive ]]; then
            plutil -replace destination -string export "$plist"
        fi
        xcodebuild -exportArchive -archivePath "$out" -exportPath "$dest/Distribution" -exportOptionsPlist "$plist" -allowProvisioningUpdates ;;
    *) echo "Usage: $0 sim|archive|upload" >&2; exit 2 ;;
esac

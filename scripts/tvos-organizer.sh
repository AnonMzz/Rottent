#!/bin/bash
# Keep the signed app from Xcode's distribution export together with its
# original symbols. Useful for the Organizer's first App Store Connect record
# when the team has no Apple TV registered for development.
set -euo pipefail
cd "$(dirname "$0")/.."
dest="$PWD/target/rottent-tv"
package=${1:-"$dest/Distribution/Rottent TV.ipa"}
source_archive="$dest/RottentTV.xcarchive"
stage=$(mktemp -d "$dest/Organizer.XXXXXX")
ditto -x -k "$package" "$stage"
app="$stage/Payload/RottentTV.app"
codesign --verify --deep --strict "$app"
info=$(codesign -dv --verbose=4 "$app" 2>&1)
identity=$(echo "$info" | sed -n 's/^Authority=\(Apple Distribution: .*\)/\1/p')
team=$(echo "$info" | sed -n 's/^TeamIdentifier=//p')
[[ -n "$identity" && -n "$team" ]]
for key in CFBundleIdentifier CFBundleVersion CFBundleShortVersionString; do
    [[ "$(plutil -extract "$key" raw "$app/Info.plist")" == "$(plutil -extract "ApplicationProperties.$key" raw "$source_archive/Info.plist")" ]]
done
[[ "$(dwarfdump --uuid "$app/RottentTV" | awk '{print $2}')" == "$(dwarfdump --uuid "$source_archive/Products/Applications/RottentTV.app/RottentTV" | awk '{print $2}')" ]]
out="$stage/RottentTV-Internal.xcarchive"
mkdir -p "$out/Products/Applications"
cp -cR "$source_archive/"{Info.plist,Assets,Signatures,dSYMs} "$out/"
mv "$app" "$out/Products/Applications/"
plutil -replace ApplicationProperties.Team -string "$team" "$out/Info.plist"
plutil -replace ApplicationProperties.SigningIdentity -string "$identity" "$out/Info.plist"
plutil -replace Name -string "Rottent TV Internal" "$out/Info.plist"
codesign --verify --deep --strict "$out/Products/Applications/RottentTV.app"
echo "$out"

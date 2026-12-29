#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
dest="$PWD/target/native"
mkdir -p "$dest"
name=RottentSession
options=(-O)
if [[ ${1:-} == test ]]; then name=TestSession; options+=(-DLOCAL_TEST); fi
swiftc -emit-executable -swift-version 5 -target arm64-apple-macos13.0 -framework Virtualization "${options[@]}" native/Session.swift native/Upload.swift -o "$dest/$name"
codesign --force --sign - --entitlements native/session.entitlements "$dest/$name"

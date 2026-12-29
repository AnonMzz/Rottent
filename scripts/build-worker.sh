#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
dest="$PWD/target/native"
mkdir -p "$dest"
zig=zig-aarch64-macos-0.14.1
if [[ ! -x "$dest/$zig/zig" ]]; then
    curl -fsSL --retry 3 "https://ziglang.org/download/0.14.1/$zig.tar.xz" -o "$dest/zig.tar.xz"
    echo "39f3dc5e79c22088ce878edc821dedb4ca5a1cd9f5ef915e9b3cc3053e8faefa  $dest/zig.tar.xz" | shasum -a 256 -c -
    tar -xf "$dest/zig.tar.xz" -C "$dest"
fi
cat > "$dest/cc" <<'CC'
#!/bin/bash
args=()
for arg in "$@"; do
    case "$arg" in --target=*) ;; *) args+=("$arg");; esac
done
exec "$ZIG" cc -target aarch64-linux-musl -fno-sanitize=all "${args[@]}"
CC
cat > "$dest/ar" <<'AR'
#!/bin/bash
exec "$ZIG" ar "$@"
AR
chmod +x "$dest/cc" "$dest/ar"
export ZIG="$dest/$zig/zig"
export CC_aarch64_unknown_linux_musl="$dest/cc"
export AR_aarch64_unknown_linux_musl="$dest/ar"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_DIR="$dest/cargo"
cargo build --manifest-path worker/Cargo.toml --release --locked --target aarch64-unknown-linux-musl -j 6 "$@"

# Shared with Windows. This binary runs only inside the Linux VPN guest.
(
    cd native/windows
    CGO_ENABLED=0 GOOS=linux GOARCH=arm64 go build -mod=readonly -tags=disable_libutp,nosqlite \
        -trimpath -ldflags '-s -w' -o "$dest/rottent-cloud" ./cmd/cloud
)

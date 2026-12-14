#!/usr/bin/env bash
set -euo pipefail
# Package one native target; the caller builds it first.
VERSION="${1#v}"
TARGET="${2:?provide the compiled target}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][A-Za-z0-9.-]+)?$ ]] || { echo "Invalid version" >&2; exit 1; }
[[ "$TARGET" =~ ^[A-Za-z0-9_-]+$ ]] || { echo "Invalid target" >&2; exit 1; }
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${3:-$ROOT/target/$TARGET/release}"
DIST_DIR="${4:-$ROOT/dist/$TARGET}"
EXT=""
[[ "$TARGET" != *windows* ]] || EXT=".exe"
for binary in "savor-cli$EXT" "savor-daemon$EXT"; do
    [[ -s "$BIN_DIR/$binary" ]] || { echo "Missing executable: $binary" >&2; exit 1; }
done
[[ ! -e "$DIST_DIR" ]] || { echo "Output already exists; choose a fresh directory" >&2; exit 1; }
ARCHIVE_NAME="savor-v$VERSION-$TARGET"
STAGE_DIR="$DIST_DIR/$ARCHIVE_NAME"
mkdir -p "$STAGE_DIR"
cp "$BIN_DIR/savor-cli$EXT" "$BIN_DIR/savor-daemon$EXT" "$STAGE_DIR/"
cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/README.md" "$STAGE_DIR/"
tar -czf "$DIST_DIR/$ARCHIVE_NAME.tar.gz" -C "$DIST_DIR" "$ARCHIVE_NAME"
(
    cd "$DIST_DIR"
    if command -v sha256sum >/dev/null; then
        sha256sum "$ARCHIVE_NAME.tar.gz" > SHA256SUMS.txt
    else
        shasum -a 256 "$ARCHIVE_NAME.tar.gz" > SHA256SUMS.txt
    fi
)
echo "Package with both executables: $DIST_DIR/$ARCHIVE_NAME.tar.gz"

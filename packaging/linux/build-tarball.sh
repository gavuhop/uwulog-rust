#!/usr/bin/env bash
# ==============================================================================
# build-tarball.sh - Build portable .tar.gz package for Linux (Multi-Arch)
# Supports: x86_64, aarch64 (ARM64)
# ==============================================================================

set -e

export PATH="$HOME/.cargo/bin:$PATH"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PACKAGING_DIR="$(dirname "$SCRIPT_DIR")"
ROOT_DIR="$(dirname "$PACKAGING_DIR")"
DIST_DIR="$ROOT_DIR/dist"

# Parse CLI arguments
ARCH=""
TARGET=""
SKIP_BUILD=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --arch)
            ARCH="$2"
            shift 2
            ;;
        --target)
            TARGET="$2"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD="1"
            shift
            ;;
        -h|--help)
            echo "Usage: ./build-tarball.sh [--arch <x86_64|aarch64>] [--target <triple>] [--skip-build]"
            exit 0
            ;;
        *)
            if [ -z "$ARCH" ]; then
                ARCH="$1"
            fi
            shift
            ;;
    esac
done

# Detect or normalize architecture
if [ -z "$ARCH" ]; then
    ARCH="$(uname -m)"
fi

case "$ARCH" in
    x86_64|amd64)
        ARCH="x86_64"
        DEFAULT_TARGET="x86_64-unknown-linux-gnu"
        AGENT_TARGET="x86_64-unknown-linux-musl"
        ;;
    aarch64|arm64)
        ARCH="aarch64"
        DEFAULT_TARGET="aarch64-unknown-linux-gnu"
        AGENT_TARGET="aarch64-unknown-linux-musl"
        ;;
    *)
        DEFAULT_TARGET=""
        AGENT_TARGET=""
        ;;
esac

if [ -z "$AGENT_TARGET" ]; then
    echo "❌ Error: Unsupported Linux architecture '$ARCH' for static musl uwu-agent build."
    exit 1
fi

TARGET="${TARGET:-$DEFAULT_TARGET}"
VERSION=$(grep -m 1 '^version = ' "$ROOT_DIR/crates/ui_gpui/Cargo.toml" | cut -d '"' -f 2)
VERSION="${VERSION:-0.1.0}"

echo "========================================================"
echo " [UWU-LOG] Linux Portable Tarball Builder (.tar.gz)"
echo " Version: $VERSION | Arch: $ARCH | Target: ${TARGET:-host} | Agent: $AGENT_TARGET"
echo "========================================================"

# 1. Determine binary directory & cargo flags
HOST_ARCH="$(uname -m)"
CARGO_FLAGS=()
BIN_DIR="$ROOT_DIR/target/release"
AGENT_BIN_DIR="$ROOT_DIR/target/$AGENT_TARGET/release"

if [ -n "$TARGET" ] && [ "$ARCH" != "$HOST_ARCH" ]; then
    CARGO_FLAGS+=(--target "$TARGET")
    BIN_DIR="$ROOT_DIR/target/$TARGET/release"
elif [ -n "$TARGET" ] && [ -d "$ROOT_DIR/target/$TARGET/release" ]; then
    BIN_DIR="$ROOT_DIR/target/$TARGET/release"
fi

# 2. Build release binaries natively or cross-compiled if not skipped
if [ -z "$SKIP_BUILD" ]; then
    if command -v rustup >/dev/null 2>&1 && ! rustup target list --installed | grep -qx "$AGENT_TARGET"; then
        echo "❌ Error: Rust target '$AGENT_TARGET' is not installed (required for static uwu-agent)."
        echo "   Install it with: rustup target add $AGENT_TARGET"
        exit 1
    fi
    echo "-> Building release binaries with cargo (${CARGO_FLAGS[*]:-default host})..."
    cd "$ROOT_DIR"
    cargo build --release "${CARGO_FLAGS[@]}" --bin uwu-gui --bin uwulog
    echo "-> Building static uwu-agent with cargo (--target $AGENT_TARGET)..."
    cargo build --release --target "$AGENT_TARGET" --bin uwu-agent
else
    echo "-> Skipping cargo build (--skip-build specified)..."
    # Fallback to target/release if target triple dir not present
    if [ ! -f "$BIN_DIR/uwu-gui" ] && [ -f "$ROOT_DIR/target/release/uwu-gui" ]; then
        BIN_DIR="$ROOT_DIR/target/release"
    fi
fi

echo "   Using GUI/CLI binaries from: $BIN_DIR"
echo "   Using static uwu-agent from: $AGENT_BIN_DIR"

if [ ! -f "$BIN_DIR/uwu-gui" ] || [ ! -f "$BIN_DIR/uwulog" ]; then
    echo "❌ Error: uwu-gui or uwulog not found in $BIN_DIR!"
    exit 1
fi

if [ ! -f "$AGENT_BIN_DIR/uwu-agent" ]; then
    echo "❌ Error: Static musl uwu-agent not found at $AGENT_BIN_DIR/uwu-agent!"
    echo "   Build it with: cargo build --release --target $AGENT_TARGET --bin uwu-agent"
    exit 1
fi

# 3. Prepare staging directory
PKG_NAME="uwulog-v${VERSION}-linux-${ARCH}-portable"
STAGE_DIR="$ROOT_DIR/target/tarball_staging/$PKG_NAME"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/bin"
mkdir -p "$DIST_DIR"

# 4. Copy binaries
cp "$BIN_DIR/uwu-gui" "$STAGE_DIR/bin/"
cp "$AGENT_BIN_DIR/uwu-agent" "$STAGE_DIR/bin/"
cp "$BIN_DIR/uwulog" "$STAGE_DIR/bin/"
chmod 755 "$STAGE_DIR/bin/"*

# 5. Copy assets
cp "$PACKAGING_DIR/assets/uwulog.desktop" "$STAGE_DIR/"
cp "$PACKAGING_DIR/assets/icon_512.png" "$STAGE_DIR/uwulog.png"
mkdir -p "$STAGE_DIR/icons/hicolor"
for size in 16 32 48 64 128 256 512; do
    if [ -f "$PACKAGING_DIR/assets/icon_${size}.png" ]; then
        mkdir -p "$STAGE_DIR/icons/hicolor/${size}x${size}/apps"
        cp "$PACKAGING_DIR/assets/icon_${size}.png" "$STAGE_DIR/icons/hicolor/${size}x${size}/apps/uwulog.png"
    fi
done

# 6. Standalone installer script
cat << 'EOF' > "$STAGE_DIR/install.sh"
#!/usr/bin/env bash
set -e

INSTALL_PREFIX="${1:-/usr/local}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "Installing Uwu Log to $INSTALL_PREFIX..."

mkdir -p "$INSTALL_PREFIX/bin"
cp "$SCRIPT_DIR/bin/uwu-gui" "$INSTALL_PREFIX/bin/"
cp "$SCRIPT_DIR/bin/uwu-agent" "$INSTALL_PREFIX/bin/"
cp "$SCRIPT_DIR/bin/uwulog" "$INSTALL_PREFIX/bin/"
chmod 755 "$INSTALL_PREFIX/bin/"*

# Desktop Entry & Icons
mkdir -p "$INSTALL_PREFIX/share/applications"
mkdir -p "$INSTALL_PREFIX/share/pixmaps"
cp "$SCRIPT_DIR/uwulog.desktop" "$INSTALL_PREFIX/share/applications/"
chmod 644 "$INSTALL_PREFIX/share/applications/uwulog.desktop"

# If installed into user/custom prefix (like ~/.local), resolve absolute paths for desktop Exec & Icon
if [ "$INSTALL_PREFIX" != "/usr" ]; then
    sed -i "s|^Exec=uwu-gui|Exec=$INSTALL_PREFIX/bin/uwu-gui|g" "$INSTALL_PREFIX/share/applications/uwulog.desktop" 2>/dev/null || true
    sed -i "s|^Icon=uwulog|Icon=$INSTALL_PREFIX/share/icons/hicolor/512x512/apps/uwulog.png|g" "$INSTALL_PREFIX/share/applications/uwulog.desktop" 2>/dev/null || true
fi

# Install all icons
if [ -d "$SCRIPT_DIR/icons/hicolor" ]; then
    mkdir -p "$INSTALL_PREFIX/share/icons/hicolor"
    cp -r "$SCRIPT_DIR/icons/hicolor/"* "$INSTALL_PREFIX/share/icons/hicolor/"
fi
mkdir -p "$INSTALL_PREFIX/share/icons/hicolor/512x512/apps"
cp "$SCRIPT_DIR/uwulog.png" "$INSTALL_PREFIX/share/icons/hicolor/512x512/apps/uwulog.png"

# Pixmap fallback
if [ -f "$SCRIPT_DIR/icons/hicolor/256x256/apps/uwulog.png" ]; then
    cp "$SCRIPT_DIR/icons/hicolor/256x256/apps/uwulog.png" "$INSTALL_PREFIX/share/pixmaps/uwulog.png"
else
    cp "$SCRIPT_DIR/uwulog.png" "$INSTALL_PREFIX/share/pixmaps/uwulog.png"
fi

# Update desktop & icon caches
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$INSTALL_PREFIX/share/applications" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$INSTALL_PREFIX/share/icons/hicolor" || true
fi
if command -v gtk4-update-icon-cache >/dev/null 2>&1; then
    gtk4-update-icon-cache -q -t -f "$INSTALL_PREFIX/share/icons/hicolor" || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 --noincremental 2>/dev/null || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
    kbuildsycoca5 --noincremental 2>/dev/null || true
fi

echo "✅ Uwu Log successfully installed to $INSTALL_PREFIX/bin/uwulog!"
EOF
chmod 755 "$STAGE_DIR/install.sh"

# 7. Standalone uninstaller script
cat << 'EOF' > "$STAGE_DIR/uninstall.sh"
#!/usr/bin/env bash
set -e

INSTALL_PREFIX="${1:-/usr/local}"
echo "Uninstalling Uwu Log from $INSTALL_PREFIX..."

rm -f "$INSTALL_PREFIX/bin/uwu-gui"
rm -f "$INSTALL_PREFIX/bin/uwu-agent"
rm -f "$INSTALL_PREFIX/bin/uwulog"
rm -f "$INSTALL_PREFIX/share/applications/uwulog.desktop"
for size in 16 32 48 64 128 256 512; do
    rm -f "$INSTALL_PREFIX/share/icons/hicolor/${size}x${size}/apps/uwulog.png"
done
rm -f "$INSTALL_PREFIX/share/pixmaps/uwulog.png"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$INSTALL_PREFIX/share/applications" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$INSTALL_PREFIX/share/icons/hicolor" || true
fi

echo "✅ Uwu Log successfully uninstalled."
EOF
chmod 755 "$STAGE_DIR/uninstall.sh"

# 8. Compress tarball
OUTPUT_TARBALL="$DIST_DIR/${PKG_NAME}.tar.gz"
cd "$ROOT_DIR/target/tarball_staging"
tar -czf "$OUTPUT_TARBALL" "$PKG_NAME"

echo ""
echo "✅ Successfully built Linux portable tarball: $OUTPUT_TARBALL"
ls -lh "$OUTPUT_TARBALL"

#!/bin/bash
set -e

# FreeFlowPack Gateway - Build and Release Script
# Usage: ./scripts/build.sh [version]

VERSION=${1:-$(grep '^version =' Cargo.toml | head -1 | cut -d'"' -f2)}
IMAGE_NAME="ghcr.io/pdsk96/freeflowpack-gateway"
BINARY_NAME="freeflowpack-gateway"

echo "Building FreeFlowPack Gateway v$VERSION"

# Build release binary
echo "Building release binary..."
cargo build --release --locked

# Create release directory
RELEASE_DIR="target/release-artifacts"
mkdir -p "$RELEASE_DIR"

# Copy binary
cp "target/release/freeflowpack-gateway" "$RELEASE_DIR/$BINARY_NAME"

# Generate checksums
echo "Generating checksums..."
cd "$RELEASE_DIR"
sha256sum "$BINARY_NAME" > "$BINARY_NAME.sha256"
sha512sum "$BINARY_NAME" > "$BINARY_NAME.sha512"

# Create Docker image
echo "Building Docker image..."
cd ..
docker build -t "$IMAGE_NAME:$VERSION" -t "$IMAGE_NAME:latest" .

# Save Docker image
docker save "$IMAGE_NAME:$VERSION" | gzip > "$RELEASE_DIR/freeflowpack-gateway-docker-$VERSION.tar.gz"

# Generate checksums for Docker image
cd "$RELEASE_DIR"
sha256sum "freeflowpack-gateway-docker-$VERSION.tar.gz" > "freeflowpack-gateway-docker-$VERSION.tar.gz.sha256"

echo ""
echo "Release artifacts in $RELEASE_DIR:"
ls -la "$RELEASE_DIR"

echo ""
echo "To publish:"
echo "  1. Create GitHub release with tag v$VERSION"
echo "  2. Upload artifacts from $RELEASE_DIR"
echo "  3. Docker: docker push ghcr.io/pdsk96/freeflowpack-gateway:$VERSION"
echo "  4. Docker: docker push ghcr.io/pdsk96/freeflowpack-gateway:latest"

#!/usr/bin/env bash
# Builds the binary inside Docker and extracts it to ./dist/image-extract
set -euo pipefail

mkdir -p dist

echo "Building..."
docker build --target builder -t image-extract:build .

id=$(docker create image-extract:build)
docker cp "$id:/app/target/release/image-extract" dist/image-extract
docker rm "$id" >/dev/null

chmod +x dist/image-extract
echo "Done: dist/image-extract"

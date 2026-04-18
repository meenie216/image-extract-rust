#!/usr/bin/env bash
# Watch a directory and extract photos from each new image file.
#
# Usage:
#   ./watch.sh <watch-dir> <output-dir> <processed-dir> <errored-dir> [image-extract args...]
#
# Example:
#   ./watch.sh ~/scans/inbox ~/photos/output ~/scans/done ~/scans/failed \
#     --size frameo=1280x800
#
# Requires: inotify-tools  (apt install inotify-tools)
#           image-extract  (run ./build.sh first)
set -euo pipefail

WATCH_DIR="${1:?Usage: $0 <watch-dir> <output-dir> <processed-dir> <errored-dir> [extra args...]}"
OUTPUT_DIR="${2:?}"
PROCESSED_DIR="${3:?}"
ERRORED_DIR="${4:?}"
shift 4

EXTRACTOR="${EXTRACTOR:-$(dirname "$0")/dist/image-extract}"

if ! command -v inotifywait &>/dev/null; then
    echo "inotify-tools not found. Install with: apt install inotify-tools" >&2
    exit 1
fi

if [[ ! -x "$EXTRACTOR" ]]; then
    echo "image-extract not found at $EXTRACTOR — run ./build.sh first" >&2
    exit 1
fi

mkdir -p "$OUTPUT_DIR" "$PROCESSED_DIR" "$ERRORED_DIR"

echo "Watching $WATCH_DIR"
echo "  output    -> $OUTPUT_DIR"
echo "  processed -> $PROCESSED_DIR"
echo "  errored   -> $ERRORED_DIR"

inotifywait -m -e close_write,moved_to --format '%f' "$WATCH_DIR" \
| while read -r filename; do
    filepath="$WATCH_DIR/$filename"

    # Skip non-files (e.g. subdirectory events)
    [[ -f "$filepath" ]] || continue

    echo "[$filename] processing..."

    if "$EXTRACTOR" "$filepath" "$OUTPUT_DIR" "$@"; then
        mv "$filepath" "$PROCESSED_DIR/$filename"
        echo "[$filename] done"
    else
        code=$?
        mv "$filepath" "$ERRORED_DIR/$filename"
        if [[ $code -eq 1 ]]; then
            echo "[$filename] no photos found"
        else
            echo "[$filename] error (exit $code)"
        fi
    fi
done

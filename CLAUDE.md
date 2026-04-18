# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Build

Requires Docker — no local Rust or OpenCV install needed.

```bash
./build.sh            # builds in Docker, extracts binary to ./dist/image-extract
chmod +x build.sh watch.sh
```

The Dockerfile uses a two-stage build: `rust:bookworm` builder + `debian:bookworm-slim` runtime.
Dependency layer is cached separately from source so incremental builds are fast.

## Run

```bash
# Single file, full resolution only
./dist/image-extract scan.jpg ./output

# Single file with extra sizes (creates output/full/ and output/frameo/)
./dist/image-extract scan.jpg ./output --size frameo=1280x800

# Multiple sizes
./dist/image-extract scan.jpg ./output --size frameo=1280x800 --size hd=1920x1080
```

**Exit codes:** 0 = photos extracted, 1 = no photos found, 2 = error

Extracted paths are printed to stdout (one per line), suitable for piping.

## Watch pipeline

```bash
# Install inotify-tools once: apt install inotify-tools

./watch.sh ./inbox ./output ./processed ./errored --size frameo=1280x800
```

`watch.sh` calls `image-extract` for each file arriving in `./inbox` via `inotifywait`,
then moves the source file to `./processed` (exit 0) or `./errored` (exit 1/2).

## Architecture

Single file (`src/main.rs`), ~250 lines. Two logical sections:

**CLI / orchestration** (`run`)
- Parses `--size name=WxH` specs (repeatable)
- With sizes: writes full res to `output/full/`, variants to `output/<name>/`
- Without sizes: writes directly to `output/`
- Rotates portrait photos to landscape before saving

**Extraction pipeline** (`extract_photos` → `correct_perspective`)
1. BGR → grayscale → invert → binary threshold (value 30)
2. Morphological close (15×15) fills gaps inside photo regions
3. Morphological open (5×5) removes noise
4. `findContours` → filter by area (1–90% of image), aspect ratio (0.2–5.0), min size (200×200px), fill ratio (≥60%), IoU overlap (>30% = duplicate)
5. Per candidate: `minAreaRect` → `boxPoints` → `orderPoints` → perspective warp; falls back to bounding-box crop on failure

## Runtime dependencies

The binary links against system OpenCV shared libs. On the build host, `dist/image-extract`
needs `libopencv-core406 libopencv-imgcodecs406 libopencv-imgproc406` (Debian bookworm packages).
Run via the Docker runtime image if the host doesn't have these.

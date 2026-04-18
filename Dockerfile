# ── build stage ──────────────────────────────────────────────────────────────
FROM rust:1-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    libopencv-dev \
    libclang-dev \
    clang \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Cache dependencies separately from source
COPY Cargo.toml ./
RUN mkdir -p src && echo 'fn main() {}' > src/main.rs \
    && cargo build --release 2>/dev/null; true
RUN rm -f target/release/image-extract target/release/deps/image_extract*

COPY src ./src
RUN touch src/main.rs && cargo build --release

# ── runtime stage ─────────────────────────────────────────────────────────────
FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    libopencv-core406 \
    libopencv-imgcodecs406 \
    libopencv-imgproc406 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/image-extract /usr/local/bin/image-extract

ENTRYPOINT ["image-extract"]

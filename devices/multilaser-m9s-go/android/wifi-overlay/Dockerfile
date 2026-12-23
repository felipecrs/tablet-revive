FROM debian:bookworm-slim
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    aapt apksigner default-jre-headless \
    && rm -rf /var/lib/apt/lists/*

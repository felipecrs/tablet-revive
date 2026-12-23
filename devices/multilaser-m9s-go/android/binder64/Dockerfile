# gcc 7.5, the oldest packaged ARM compiler close to the stock kernel's Linaro 5.3.1
FROM ubuntu:18.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    gcc libc6-dev gcc-arm-linux-gnueabihf libc6-dev-armhf-cross make bc bison flex libssl-dev \
    libelf-dev xz-utils kmod curl ca-certificates python3 \
    && rm -rf /var/lib/apt/lists/*

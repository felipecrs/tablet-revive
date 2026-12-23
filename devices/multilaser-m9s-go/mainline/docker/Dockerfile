# Everything the mainline test kernel, its test userspace and its review checks need, so that
# nothing but Docker is installed on the computer. Used by ../docker.sh.
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
		bc binutils-or1k-elf bison bzip2 ca-certificates ccache cpio curl device-tree-compiler flex \
		gcc gcc-arm-linux-gnueabihf git kmod libc6-dev libc6-dev-armhf-cross libelf-dev libssl-dev \
		make perl python3 python3-dev python3-ply swig xz-utils yamllint \
	&& rm -rf /var/lib/apt/lists/*
# The device tree schema checker for check.sh (Debian does not package it), installed with uv
# (https://docs.astral.sh/uv/guides/integration/docker/).
COPY --from=ghcr.io/astral-sh/uv:0.14.0 /uv /usr/local/bin/uv
RUN UV_TOOL_DIR=/opt/uv-tools UV_TOOL_BIN_DIR=/usr/local/bin \
	uv tool install --no-cache --python /usr/bin/python3 dtschema==2026.12
# `git am` of the patches needs a committer; ccache must not miss just because the image was rebuilt
ENV GIT_COMMITTER_NAME=build GIT_COMMITTER_EMAIL=build@localhost CCACHE_COMPILERCHECK=content

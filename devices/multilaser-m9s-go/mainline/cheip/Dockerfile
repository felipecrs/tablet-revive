# pmbootstrap, run privileged by build.sh: it makes its own chroots and loop devices, and refuses
# to run as root.
FROM debian:trixie-slim
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
	ca-certificates git openssl python3 sudo kpartx e2fsprogs fdisk util-linux xz-utils procps \
	&& rm -rf /var/lib/apt/lists/*
RUN useradd -m -u 1000 builder && echo 'builder ALL=(ALL) NOPASSWD: ALL' >/etc/sudoers.d/builder
USER builder

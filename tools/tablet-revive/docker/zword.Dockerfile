# zword (decompiler, https://github.com/sai2fast/zword, Apache-2.0), pinned by the release's SHA-256.
# Embedded in tablet-revive, which builds it on first use and runs it with no network.
FROM debian:trixie-slim
ADD --checksum=sha256:fc0be176b38b44ad92f2dbb2c28f6dd021b75d61ebed87bec10da95458811e1c \
	https://github.com/sai2fast/zword/releases/download/v0.2.4/zword-v0.2.4-x86_64-unknown-linux-gnu.tar.gz /tmp/zword.tar.gz
RUN mkdir /opt/zword && tar -xzf /tmp/zword.tar.gz -C /opt/zword --strip-components=1 && rm /tmp/zword.tar.gz
ENV PATH=/opt/zword:/opt/zword/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

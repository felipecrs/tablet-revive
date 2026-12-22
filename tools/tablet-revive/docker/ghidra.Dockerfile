# Ghidra, headless, pinned by the official release's SHA-256. Embedded in tablet-revive, which
# builds it on first use and runs it with no network, for what zword leaves incomplete.
FROM eclipse-temurin:25-jdk
ADD --checksum=sha256:2c2cd776db3c1f6a097ba418922378ac3649cadd5e844a6f5f088ae628a7be67 \
	https://github.com/NationalSecurityAgency/ghidra/releases/download/Ghidra_12.2_build/ghidra_12.2_PUBLIC_20261016.zip /tmp/ghidra.zip
RUN apt-get update && apt-get install -y --no-install-recommends unzip \
	&& unzip -q /tmp/ghidra.zip -d /opt && mv /opt/ghidra_* /opt/ghidra \
	&& rm -rf /tmp/ghidra.zip /var/lib/apt/lists/*

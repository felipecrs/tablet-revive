#!/bin/bash
# Get a GSI ready for `tablet-revive userspace`. On Linux or in WSL, with Docker, debugfs and python3.
#
#   prepare.sh <gsi.img.xz> <out dir>     after ../binder64/build.sh
#
# The out dir holds the raw system image (about 1.5 GB), its runtime APEX payloads, the module
# and a Java hello world.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$2/apex"
out=$(cd "$2" && pwd)
xz -dc "$1" >"$out/system.img"

for apex in $(debugfs -R 'ls -p /system/apex' "$out/system.img" 2>/dev/null | cut -d/ -f6 |
	grep -E '\.(runtime|art|i18n|tzdata|conscrypt|os\.statsd)\.c?apex$'); do
	debugfs -R "dump /system/apex/$apex $out/apex/$apex" "$out/system.img" 2>/dev/null
	python3 -I - "$out/apex/$apex" <<'EOF'
import io, sys, zipfile

z = zipfile.ZipFile(sys.argv[1])
if "original_apex" in z.namelist():  # a compressed APEX (.capex)
    z = zipfile.ZipFile(io.BytesIO(z.read("original_apex")))
with open(sys.argv[1].rsplit(".", 1)[0] + ".img", "wb") as f:
    f.write(z.read("apex_payload.img"))
EOF
	rm "$out/apex/$apex"
done

cp "$here"/{device.sh,inside.sh} "$HOME/binder64/binder64.ko" "$out/"
docker run --rm -v "$here:/src:ro" -v "$out:/out" ubuntu:22.04 bash -ec '
	apt-get update -qq >/dev/null
	apt-get install -qq -y default-jdk-headless dalvik-exchange >/dev/null
	javac --release 8 -d /tmp /src/Hello.java
	cd /tmp && dalvik-exchange --dex --output=/out/hello.dex Hello.class'
ls -l "$out" "$out/apex"

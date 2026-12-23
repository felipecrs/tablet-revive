#!/bin/bash
# Build the Wi-Fi overlay for Android 12.1, in Docker (boot/prepare.sh runs this).
#
#   build.sh <framework-res.apk of the image> <out.apk>
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)

if [ ! -f /.dockerenv ]; then
	res=$(cd "$here/../../overlay/res" && pwd)
	base=$(realpath "$1")
	out=$(realpath -m "$2")
	image=overlay-build:$(sha256sum "$here/Dockerfile" | cut -c1-12)
	docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" "$here" >/dev/null
	exec docker run --rm --user "$(id -u):$(id -g)" -v "$here:$here:ro" -v "$res:$res:ro" \
		-v "$base:$base:ro" -v "${out%/*}:${out%/*}" "$image" bash "$here/build.sh" "$base" "$out"
fi

cd /tmp
aapt2 compile --dir "$here/../../overlay/res" -o res.zip
aapt2 link -I "$1" --manifest "$here/AndroidManifest.xml" res.zip -o overlay.apk
# the product partition is what lets it overlay the Wi-Fi settings, so any key will do
keytool -genkeypair -keystore key.jks -storepass throwaway -keypass throwaway -alias a \
	-keyalg RSA -keysize 2048 -validity 10000 -dname CN=m9s 2>/dev/null
apksigner sign --ks key.jks --ks-pass pass:throwaway --min-sdk-version 27 --out "$2" overlay.apk
rm -f "$2.idsig"

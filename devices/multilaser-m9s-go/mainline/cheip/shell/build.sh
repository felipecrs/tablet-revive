#!/bin/bash
# Build the shell of the Cheip OS release the image installs, with the patches in this folder:
# cheip/shell/build.sh OUT VERSION -> OUT/cheip-shell. Needs Docker; the sysroot, the crates and the
# objects stay in the docker volumes <A50>-cheip-shell and <A50>-cheip-crates.
#
# The release starts the camera preview at 1280x960 only, which the rear VGA sensor cannot give.
# TODO: drop once a Cheip release previews a smaller sensor (the patch's header has the link).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
out=${1:?usage: build.sh OUT VERSION}
name=${A50:-a50}
# the release cheip/build.sh installs, and the commit of it: a new release fails below until this
# line is updated too
tag=v${2:?usage: build.sh OUT VERSION}
commit=548d236b2118a703c59fd9cd0c6af5f999d900b7

mkdir -p "$out"
docker run --rm -i -v "$name-cheip-shell:/work" -v "$name-cheip-crates:/usr/local/cargo/registry" \
	-v "$here:/patches:ro" -v "$out:/out" rust:1-trixie sh -es "$tag" "$commit" <<'EOF'
export DEBIAN_FRONTEND=noninteractive USER=root
# Cheip's own scripts, which expect to run as a user with sudo
printf '#!/bin/sh\nexec "$@"\n' >/usr/local/bin/sudo && chmod +x /usr/local/bin/sudo
apt-get update -qq
apt-get install -y -qq clang lld llvm libclang-dev pkg-config ninja-build python3 file curl libfontconfig1-dev libxkbcommon-dev >/dev/null
rustup target add armv7-unknown-linux-musleabihf >/dev/null
git clone -q --depth 1 -b "$1" https://github.com/cheipstudio-cmyk/cheip-os /tmp/src
cd /tmp/src
[ "$(git rev-parse HEAD)" = "$2" ] || { echo "$1 is no longer commit $2" >&2; exit 1; }
git apply /patches/*.patch
[ -e /work/sysroot/.done ] || { sh scripts/cross-sysroot.sh /work/sysroot; touch /work/sysroot/.done; }
SYSROOT=/work/sysroot
. scripts/cross-env.sh
cd shell
# the renderer cheip-session picks on this tablet (femtovg), without the release's Skia
CARGO_TARGET_DIR=/work/target cargo build --locked --release --target $RTARGET \
	--no-default-features --features device --bin cheip-shell
llvm-strip -o /out/cheip-shell /work/target/$RTARGET/release/cheip-shell
EOF
ls -l "$out/cheip-shell"

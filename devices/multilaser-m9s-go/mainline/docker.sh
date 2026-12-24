#!/bin/bash
# Run a command in the build container (docker/Dockerfile), on Linux or in WSL. The kernel tree,
# the outputs and the compiler cache stay in $HOME/a50, mounted at the same paths, so nothing
# else is installed on the computer.
#
#   docker.sh bash build.sh            # relative to this directory
#   docker.sh bash stub/build.sh
#
# A50, BOOT_SECONDS, WATCH_SECONDS, OUT, TOUCH_FIRMWARE, STOCK_BOOT, NAND_ROOT and
# FASTBOOT_ON_RESET are passed through.
# A50=<name> uses $HOME/<name> instead of $HOME/a50; the compiler cache stays shared.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$HOME/${A50:-a50}
cache=$HOME/a50/ccache
fw=${TOUCH_FIRMWARE:-$HOME/tablet-private/multilaser-m9s-go/gsl1680-multilaser-m9s-go.fw}
boot=${STOCK_BOOT:-$HOME/tablet-private/multilaser-m9s-go/boot.img}
# storage/delink.py reads the stock kernel's symbols with the tool there
reading=$(cd "$here/../../../tools/kernel-reading" && pwd)
mkdir -p "$work/out" "$cache"
# tagged by the Dockerfile's hash, so an unchanged one costs no build and no registry lookup
image=a50-build:$(sha256sum "$here/docker/Dockerfile" | cut -c1-12)
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" "$here/docker" >/dev/null
args=(--rm --user "$(id -u):$(id -g)" -w "$here" -v "$here:$here:ro" -v "$work:$work" -v "$cache:$cache"
	-v "$reading:$reading:ro"
	-e "HOME=$HOME" -e "CCACHE_DIR=$cache" -e A50 -e CARD_ROOT -e NAND_ROOT -e FASTBOOT_ON_RESET -e BOOT_SECONDS -e WATCH_SECONDS -e OUT
	# the kernel records who built it; a new container hostname would relink it on every run
	-e KBUILD_BUILD_USER=build -e KBUILD_BUILD_HOST=a50-build)
# the private files the build reads; both may sit in one folder, which is mounted once
mounted=
for private in "TOUCH_FIRMWARE=$fw" "STOCK_BOOT=$boot"; do
	file=${private#*=}
	[ -f "$file" ] || continue
	dir=$(dirname "$file")
	args+=(-e "$private")
	[ "$dir" = "$mounted" ] || args+=(-v "$dir:$dir:ro")
	mounted=$dir
done
exec docker run "${args[@]}" "$image" "$@"

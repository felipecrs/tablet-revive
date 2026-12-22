#!/bin/bash
# Run a command in the build container (docker/Dockerfile), on Linux or in WSL. The kernel tree,
# the outputs and the compiler cache stay in $HOME/a50, mounted at the same paths, so nothing
# else is installed on the computer.
#
#   docker.sh bash build.sh            # relative to this directory
#   docker.sh bash stub/build.sh
#
# A50, BOOT_SECONDS, WATCH_SECONDS, OUT and TOUCH_FIRMWARE are passed through. A50=<name> uses
# $HOME/<name> instead of $HOME/a50; the compiler cache stays shared.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$HOME/${A50:-a50}
cache=$HOME/a50/ccache
fw=${TOUCH_FIRMWARE:-/mnt/d/Backups/multilaser-m9s-go/mainline-test/firmware/gsl1680-multilaser-m9s-go.fw}
mkdir -p "$work/out" "$cache"
# tagged by the Dockerfile's hash, so an unchanged one costs no build and no registry lookup
image=a50-build:$(sha256sum "$here/docker/Dockerfile" | cut -c1-12)
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" "$here/docker" >/dev/null
args=(--rm --user "$(id -u):$(id -g)" -w "$here" -v "$here:$here:ro" -v "$work:$work" -v "$cache:$cache"
	-e "HOME=$HOME" -e "CCACHE_DIR=$cache" -e A50 -e CARD_ROOT -e BOOT_SECONDS -e WATCH_SECONDS -e OUT
	# the kernel records who built it; a new container hostname would relink it on every run
	-e KBUILD_BUILD_USER=build -e KBUILD_BUILD_HOST=a50-build)
if [ -f "$fw" ]; then
	args+=(-e "TOUCH_FIRMWARE=$fw" -v "$(dirname "$fw"):$(dirname "$fw"):ro")
fi
exec docker run "${args[@]}" "$image" "$@"

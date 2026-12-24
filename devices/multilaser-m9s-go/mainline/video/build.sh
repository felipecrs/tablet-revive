#!/bin/bash
# Build the video test userland into $HOME/<A50>/out/video.tar.gz (in Linux or WSL).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=$HOME/${A50:-a50}/out
mkdir -p "$out"
docker build -q -o "type=local,dest=$out" "$here" >/dev/null
ls -l "$out/video.tar.gz"

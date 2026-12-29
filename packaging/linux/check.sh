#!/usr/bin/env bash
set -euo pipefail

app=$1

for plugin in "$app"/usr/lib/gstreamer-1.0/*.so; do
  fallbacks=$(printf '%s:' "$app"/usr/lib/fallback/*)
  if LD_LIBRARY_PATH=$fallbacks ldd "$plugin" | grep 'not found'; then
    echo "Faltam bibliotecas em $(basename "$plugin")" >&2
    exit 1
  fi
done

"$app/AppRun" --self-check

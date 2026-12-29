#!/usr/bin/env bash
set -euo pipefail

destination=$1
github=https://github.com

download() {
  local name=$1 url=$2 sha256=$3
  curl -fsSL --retry 3 -o "$destination/$name" "$url"
  echo "$sha256  $destination/$name" | sha256sum --check --quiet
  chmod +x "$destination/$name"
}

download linuxdeploy \
  $github/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage \
  c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
download appimagetool \
  $github/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
  ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
download runtime \
  $github/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
  2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

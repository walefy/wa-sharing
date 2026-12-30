#!/usr/bin/env bash
set -euo pipefail

tools=$1
output=$2
here=$(dirname "$(readlink -f "$0")")
system=/usr/lib/x86_64-linux-gnu
app=$(mktemp -d)/AppDir
lib=$app/usr/lib
webkit=$app$system/webkit2gtk-4.1

export APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64

gstreamer_plugins=(
  app audioconvert audiomixer audioresample audiotestsrc coreelements dtls gtk gtkwayland libav nice
  nvcodec opengl opus pipewire pulseaudio rtp rtpmanager sctp srtp va videoconvertscale
  videoparsersbad videorate videotestsrc volume webrtc x264
)
libraries_from_the_system=('libva.so*' 'libva-*' 'libwayland-*')

copy_plugins() {
  mkdir -p "$lib/gstreamer-1.0"
  for plugin in "${gstreamer_plugins[@]}"; do
    cp "$system/gstreamer-1.0/libgst$plugin.so" "$lib/gstreamer-1.0/"
  done
  cp "$system/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner" "$lib/gstreamer-1.0/"
}

copy_webkit() {
  mkdir -p "$webkit"
  cp -r $system/webkit2gtk-4.1/{WebKitNetworkProcess,WebKitWebProcess,injected-bundle} "$webkit/"
  if [ -e $system/webkit2gtk-4.1/WebKitGPUProcess ]; then
    cp $system/webkit2gtk-4.1/WebKitGPUProcess "$webkit/"
  fi
}

copy_gtk() {
  local loaders=lib/gdk-pixbuf-2.0/loaders
  mkdir -p "$app/usr/$loaders" "$lib/gio/modules" "$app/usr/share/glib-2.0/schemas"
  cp $system/gdk-pixbuf-2.0/2.10.0/loaders/libpixbufloader-svg.so "$app/usr/$loaders/"
  $system/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders "$app/usr/$loaders/libpixbufloader-svg.so" \
    | sed "s|$app/usr/||" > "$app/usr/$loaders.cache"
  cp /usr/share/glib-2.0/schemas/org.gtk.Settings.*.xml "$app/usr/share/glib-2.0/schemas/"
  glib-compile-schemas "$app/usr/share/glib-2.0/schemas"
}

add_libraries() {
  local exclusions=()
  for pattern in "${libraries_from_the_system[@]}"; do
    exclusions+=(--exclude-library "$pattern")
  done
  "$tools/linuxdeploy" --appdir "$app" "${exclusions[@]}" \
    --executable src-tauri/target/release/wa-sharing \
    --desktop-file "$here/wa-sharing.desktop" \
    --icon-file src-tauri/icons/128x128.png --icon-filename wa-sharing \
    --custom-apprun "$here/AppRun" \
    --deploy-deps-only "$lib/gstreamer-1.0" \
    --deploy-deps-only "$lib/gdk-pixbuf-2.0/loaders" \
    --deploy-deps-only "$lib/fallback/libva.so.2" \
    --deploy-deps-only "$webkit" \
    --deploy-deps-only "$webkit/injected-bundle"
}

add_fallback_libraries() {
  for library in libva libwayland-client libwayland-cursor libwayland-egl libwayland-server; do
    local file
    file=$(basename $system/$library.so.[0-9])
    mkdir -p "$lib/fallback/$file"
    cp -L "$system/$file" "$lib/fallback/$file/"
  done
  cp -L $system/libva-{drm,x11}.so.2 "$lib/fallback/libva.so.2/"
}

make_webkit_relocatable() {
  sed -i "s|$system/webkit2gtk-4.1|././${system#/usr}/webkit2gtk-4.1|g" "$lib/libwebkit2gtk-4.1.so.0"
}

copy_plugins
copy_webkit
copy_gtk
add_fallback_libraries
add_libraries
make_webkit_relocatable

mkdir -p "$(dirname "$output")"
"$tools/appimagetool" --no-appstream --runtime-file "$tools/runtime" "$app" "$output"

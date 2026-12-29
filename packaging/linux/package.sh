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
  app coreelements dtls gtk gtkwayland libav nice nvcodec opengl pipewire rtp rtpmanager sctp srtp
  va videoconvertscale videoparsersbad videorate videotestsrc webrtc x264
)
pipewire_modules=(adapter client-device client-node metadata protocol-native rt session-manager)
libraries_from_the_system=('libva.so*' 'libva-*' 'libwayland-*')

copy_plugins() {
  mkdir -p "$lib/gstreamer-1.0"
  for plugin in "${gstreamer_plugins[@]}"; do
    cp "$system/gstreamer-1.0/libgst$plugin.so" "$lib/gstreamer-1.0/"
  done
  cp "$system/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner" "$lib/gstreamer-1.0/"
}

copy_pipewire() {
  mkdir -p "$lib/pipewire-0.3" "$lib/spa-0.2" "$app/usr/share/pipewire"
  for module in "${pipewire_modules[@]}"; do
    cp "$system/pipewire-0.3/libpipewire-module-$module.so" "$lib/pipewire-0.3/"
  done
  cp -r "$system/spa-0.2/support" "$lib/spa-0.2/"
  cp /usr/share/pipewire/client.conf "$app/usr/share/pipewire/"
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
    --deploy-deps-only "$lib/pipewire-0.3" \
    --deploy-deps-only "$lib/spa-0.2/support" \
    --deploy-deps-only "$lib/gdk-pixbuf-2.0/loaders" \
    --deploy-deps-only "$webkit" \
    --deploy-deps-only "$webkit/injected-bundle"
}

add_fallback_vaapi() {
  mkdir -p "$lib/fallback"
  cp -L $system/libva{,-drm,-wayland,-x11}.so.2 "$lib/fallback/"
}

make_webkit_relocatable() {
  sed -i "s|$system/webkit2gtk-4.1|././${system#/usr}/webkit2gtk-4.1|g" "$lib/libwebkit2gtk-4.1.so.0"
}

copy_plugins
copy_pipewire
copy_webkit
copy_gtk
add_libraries
add_fallback_vaapi
make_webkit_relocatable

mkdir -p "$(dirname "$output")"
"$tools/appimagetool" --no-appstream --runtime-file "$tools/runtime" "$app" "$output"

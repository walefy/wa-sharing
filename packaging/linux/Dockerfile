ARG NODE_VERSION=26
ARG RUST_VERSION=1.94.1

FROM node:${NODE_VERSION}-bookworm-slim AS node
FROM rust:${RUST_VERSION}-slim-bookworm AS rust

FROM ubuntu:24.04 AS build
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential ca-certificates curl desktop-file-utils file libglib2.0-bin pkg-config \
    libgstreamer-plugins-bad1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer1.0-dev \
    libgtk-3-dev libssl-dev libwebkit2gtk-4.1-dev \
    gstreamer1.0-gl gstreamer1.0-gtk3 gstreamer1.0-libav gstreamer1.0-nice gstreamer1.0-pipewire \
    gstreamer1.0-plugins-bad gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-ugly \
    librsvg2-common libspa-0.2-modules pipewire-bin
COPY --from=node /usr/local /usr/local
COPY --from=rust /usr/local/cargo /usr/local/cargo
COPY --from=rust /usr/local/rustup /usr/local/rustup
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
COPY packaging/linux/download-tools.sh /tools/
RUN /tools/download-tools.sh /tools
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY index.html tsconfig.json ./
COPY src src
COPY src-tauri src-tauri
RUN npx tauri build --no-bundle
COPY packaging/linux packaging/linux
RUN packaging/linux/package.sh /tools /out/WA-Sharing-linux-x86_64.AppImage

FROM ubuntu:24.04 AS check
RUN apt-get update && apt-get install -y --no-install-recommends \
    libasound2t64 libegl1 libfontconfig1 libfreetype6 libfribidi0 libgbm1 libgl1 libharfbuzz0b libpipewire-0.3-0t64 \
    libx11-xcb1 libxcb-dri3-0
COPY packaging/linux/check.sh /check.sh
COPY --from=build /out /out
RUN cd /tmp && /out/*.AppImage --appimage-extract >/dev/null \
    && /check.sh squashfs-root \
    && rm -rf squashfs-root

FROM scratch
COPY --from=check /out /

#!/bin/bash
# Makes the image that `port-box.mjs package` builds the deb and the rpm in, as root, in a container of plain Ubuntu 22.04. A
# program asks for the C library of the system it was built on, so the packages come from the oldest one they have to run on.
# It only installs. A change here makes a new image.
set -euo pipefail

# As setup.sh has them.
RUST=1.93.1
RUSTUP=1.29.4
NODE=24.15.0
# A package is built on the processor that it is for.
case "$(uname -m)" in
  x86_64)
    NODE_KIND=x64
    NODE_SHA256=472655581fb851559730c48763e0c9d3bc25975c59d518003fc0849d3e4ba0f6
    RUSTUP_SHA256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
    ;;
  aarch64)
    NODE_KIND=arm64
    NODE_SHA256=f3d5a797b5d210ce8e2cb265544c8e482eaedcb8aa409a8b46da7e8595d0dda0
    RUSTUP_SHA256=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125
    ;;
  *)
    echo "setup-package: there is no package for $(uname -m)" >&2
    exit 1
    ;;
esac

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
# In this order: what fetches and unpacks, what compiles, what Tauri is compiled against, what our Chromium is linked with, and what
# makes and reads an rpm.
apt-get install -y -qq --no-install-recommends \
  ca-certificates curl xz-utils unzip git \
  build-essential clang cmake pkg-config python3 \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libdbus-1-dev \
  libnss3 libasound2 libgbm1 libcups2 libudev1 \
  rpm

fetch() {
  curl -fsSL --retry 3 --retry-all-errors "$1" -o "$2"
  echo "$3  $2" | sha256sum --check --quiet
}

fetch "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-$NODE_KIND.tar.xz" /tmp/node.tar.xz "$NODE_SHA256"
tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner

export RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP/$(uname -m)-unknown-linux-gnu/rustup-init" /tmp/rustup-init "$RUSTUP_SHA256"
chmod +x /tmp/rustup-init
/tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain "$RUST"
ln -s /opt/cargo/bin/* /usr/local/bin/

# The volume is the one of the other image, where the user has this number. Ubuntu 24.04 has one with 1000 already.
# No program may name the home folder of its builder, and a hint of the page says /home/dev/project. So this home is called something else.
useradd --uid 1001 --create-home --home-dir /opt/package-builder --shell /bin/bash dev
# A new volume takes the owner of the folder it covers.
install -d -o dev -g dev /box /box/in /box/out /box/work

# What the other image compiled asks for a newer C library, so this one has a folder of its own. It lies in the checkout, because
# the app's program looks for the checkout above itself.
cat > /etc/profile.d/port-box.sh <<'PROFILE'
export LANG=C.UTF-8
export RUSTUP_HOME=/opt/rustup
export CARGO_HOME=/box/work/cargo
export CARGO_TARGET_DIR=/box/work/source/target/packages
export npm_config_cache=/box/work/npm
export CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
PROFILE

rm -rf /tmp/* /root/.npm /var/lib/apt/lists/*

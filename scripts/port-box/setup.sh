#!/bin/bash
# Makes the image of port-box.mjs, as root, in a container of plain Ubuntu 24.04. A change here makes a new image.
# It only installs. Compiling waits for the container that has no network.
#
#   setup.sh          with the newest WebKitGTK that Ubuntu 24.04 has, from its updates
#   setup.sh oldest   with the one 24.04 first came with (2.44). Our packages ask for 2.52, so it only shows what is lost there
set -euo pipefail

RUST=1.93.1
RUSTUP=1.29.4
RUSTUP_SHA256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
NODE=24.15.0
NODE_SHA256=472655581fb851559730c48763e0c9d3bc25975c59d518003fc0849d3e4ba0f6
# As package-lock.json has it. It only names the system libraries of Chromium here.
PLAYWRIGHT=1.66.1
# What counts the lines a test runs, what breaks the code to see whether a test notices, and a faster runner of tests.
LLVM_COV=0.9.4
LLVM_COV_SHA256=d01fe75620737e7319bedcee93cd3a44d312ed0c0702cff6d4ea3e1a1f98b482
MUTANTS=27.1.0
MUTANTS_SHA256=dfe6dc37d0342c891d2829b5a695aa57c2d0edecef7e7d0399a30cc6e206411e
NEXTEST=0.9.154
NEXTEST_SHA256=4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31
# The oldest Git the app takes without a warning (crates/shared/domain/src/git.rs), and the newest there was on 2026-12-28.
OLDEST_GIT=2.26.0
OLDEST_GIT_SHA256=9ece0dcb07a5e0d7366a92b613b201cca11ae368ab7687041364b3e756e495d6
NEWEST_GIT=2.56.1
NEWEST_GIT_SHA256=f0b0bf89264b9bd2e1c640363e7529643989da76281600473c50745cd34a607f

export DEBIAN_FRONTEND=noninteractive
if [ "${1:-}" = oldest ]; then
  printf "Package: *webkit2gtk* *javascriptcoregtk* gir1.2-webkit2-*\nPin: release a=noble\nPin-Priority: 1001\n" > /etc/apt/preferences.d/oldest-webkit
fi
apt-get update -qq
# In this order: what fetches and unpacks, what compiles, what Tauri draws with, what Electron needs beside
# Chromium's own libraries, the screen that is not there, and the shells, tools and SSH server the tests start. Then what the real
# window needs: its driver, a window manager, OpenGL without a graphics card, notices, a keyring, and hands and eyes
# outside of the page. Then what reads an rpm, and the two libraries of our Chromium that nothing else brings. Last, a
# sound server, whose microphone plays a tone, and what the two Gits below are compiled with.
apt-get install -y -qq --no-install-recommends \
  ca-certificates curl xz-utils unzip git \
  build-essential clang cmake pkg-config python3 \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libdbus-1-dev \
  libnss3 libasound2t64 libgbm1 libxss1 libxtst6 libsecret-1-0 libnotify4 \
  xvfb xauth dbus \
  tmux fish zsh procps psmisc lsof iproute2 openssh-client openssh-server locales tzdata \
  webkit2gtk-driver openbox libgl1-mesa-dri libegl1 libgles2 dunst gnome-keyring libsecret-tools \
  xdotool xclip x11-utils imagemagick xdg-utils desktop-file-utils \
  rpm libcups2t64 libudev1 \
  pulseaudio \
  libcurl4-openssl-dev libexpat1-dev zlib1g-dev

fetch() {
  curl -fsSL --retry 3 "$1" -o "$2"
  echo "$3  $2" | sha256sum --check --quiet
}

fetch "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.xz" /tmp/node.tar.xz "$NODE_SHA256"
tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner

export RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP/x86_64-unknown-linux-gnu/rustup-init" /tmp/rustup-init "$RUSTUP_SHA256"
chmod +x /tmp/rustup-init
/tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain "$RUST" --component clippy,rustfmt,llvm-tools
ln -s /opt/cargo/bin/* /usr/local/bin/

tool() {
  fetch "$1" /tmp/tool.tar.gz "$2"
  tar -xzf /tmp/tool.tar.gz -C /usr/local/bin --no-same-owner
}
tool "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v$LLVM_COV/cargo-llvm-cov-x86_64-unknown-linux-gnu.tar.gz" "$LLVM_COV_SHA256"
tool "https://github.com/sourcefrog/cargo-mutants/releases/download/v$MUTANTS/cargo-mutants-x86_64-unknown-linux-gnu.tar.gz" "$MUTANTS_SHA256"
tool "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST/cargo-nextest-$NEXTEST-x86_64-unknown-linux-gnu.tar.gz" "$NEXTEST_SHA256"

# Each in a folder of its own. The tests take the Git of Ubuntu, unless port-box.mjs is asked for one of these.
own_git() {
  fetch "https://mirrors.edge.kernel.org/pub/software/scm/git/git-$2.tar.xz" /tmp/git.tar.xz "$3"
  mkdir /tmp/git
  tar -xJf /tmp/git.tar.xz -C /tmp/git --strip-components=1 --no-same-owner
  make -C /tmp/git -j 6 -s prefix="/opt/git-$1" NO_TCLTK=1 NO_GETTEXT=1 NO_PERL=1 NO_PYTHON=1 NO_RUST=1 install > /dev/null
  rm -rf /tmp/git
  "/opt/git-$1/bin/git" --version
}
own_git oldest "$OLDEST_GIT" "$OLDEST_GIT_SHA256"
own_git newest "$NEWEST_GIT" "$NEWEST_GIT_SHA256"

npx --yes "playwright@$PLAYWRIGHT" install-deps chromium webkit

locale-gen en_US.UTF-8
useradd --create-home --shell /bin/bash dev
# The SSH server of the tests runs as this user (scripts/port-box/sshd.mjs), which cannot read /etc/shadow. So the
# password goes to /etc/passwd. It is a word that is in the repo, for a container that has no network.
echo 'dev:port-box' | chpasswd
pwunconv
# Each server makes its own key.
rm -f /etc/ssh/ssh_host_*
# A new volume takes the owner of the folder it covers.
install -d -o dev -g dev /box /box/in /box/out /box/work

cat > /etc/profile.d/port-box.sh <<'PROFILE'
export LANG=en_US.UTF-8
export RUSTUP_HOME=/opt/rustup
export CARGO_HOME=/box/work/cargo
export npm_config_cache=/box/work/npm
export PLAYWRIGHT_BROWSERS_PATH=/box/work/browsers
# Three compilers, and no debug info or caches for quick rebuilds: the disk is the user's.
export CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
PROFILE

# The mark. The checks that refuse to start agents look for it, together with Linux and Docker's own file
# (`TestBox` in crates/main/run-guard). Only root can write here, and nothing in a container of this image is root.
echo 'The test container of the Rust port. scripts/port-box.mjs made it.' > /etc/kangentic-port-box
chmod 0444 /etc/kangentic-port-box

rm -rf /tmp/* /root/.npm /var/lib/apt/lists/*

#!/usr/bin/env bash
# Install QEMU locally without root.
# Downloads the Ubuntu qemu-system-x86 packages plus their missing libraries,
# extracts them to ~/.local/opt/qemu, and writes a wrapper in ~/.local/bin.
# Then the gate can run with: PATH="$HOME/.local/bin:$PATH" bash gate/wave1.sh
set -euo pipefail

DEST="$HOME/.local/opt/qemu"
BIN="$HOME/.local/bin/qemu-system-x86_64"
WORK="/tmp/os-qemu-work"

if [ -x "$DEST/usr/bin/qemu-system-x86_64" ] && [ -x "$BIN" ]; then
  echo "QEMU already installed: $BIN"
  "$BIN" --version | head -1
  exit 0
fi

mkdir -p "$WORK/lists/partial" "$WORK/cache/archives/partial" "$DEST" "$HOME/.local/bin"
SRC=/etc/apt/sources.list.d/ubuntu.sources
OPTS=(-o "Dir::State::lists=$WORK/lists" -o "Dir::Cache=$WORK/cache"
      -o "Dir::Etc::sourcelist=$SRC" -o "Dir::Etc::sourceparts=-"
      -o "APT::Get::List-Cleanup=0")

echo "updating package lists"
apt-get "${OPTS[@]}" update >/dev/null

PKGS="acl cdebconf ipxe-qemu libaio1t64 libasound2-data libasound2t64 libbrlapi0.8 \
libcacard0 libdaxctl1 libdebian-installer4 libfdt1 libfuse3-3 libglib2.0-0t64 \
libibverbs1 libjpeg-turbo8 libjpeg8 libndctl6 libnewt0.52 libnl-3-200 \
libnl-route-3-200 libnspr4 libnss3 libnuma1 libpcsclite1 libpixman-1-0 libpmem1 \
libpng16-16t64 librdmacm1t64 libslang2 libslirp0 libtextwrap1 liburing2 \
libusb-1.0-0 libusbredirparser1t64 qemu-system-common qemu-system-data \
qemu-system-x86 seabios"

mkdir -p "$WORK/debs"
(
  cd "$WORK/debs"
  apt-get "${OPTS[@]}" download $PKGS >/dev/null
)
for f in "$WORK"/debs/*.deb; do
  dpkg-deb -x "$f" "$DEST"
done
# QEMU looks for BIOS and option ROM files in its datadir
cp -n "$DEST"/usr/share/seabios/* "$DEST"/usr/share/qemu/ 2>/dev/null || true
cp -n "$DEST"/usr/lib/ipxe/qemu/* "$DEST"/usr/share/qemu/ 2>/dev/null || true

cat > "$BIN" <<'EOF'
#!/bin/bash
export LD_LIBRARY_PATH="$HOME/.local/opt/qemu/usr/lib/x86_64-linux-gnu:$HOME/.local/opt/qemu/lib/x86_64-linux-gnu:${LD_LIBRARY_PATH:-}"
export QEMU_MODULE_DIR="$HOME/.local/opt/qemu/usr/lib/x86_64-linux-gnu/qemu"
exec "$HOME/.local/opt/qemu/usr/bin/qemu-system-x86_64" -L "$HOME/.local/opt/qemu/usr/share/qemu" "$@"
EOF
chmod +x "$BIN"
rm -rf "$WORK"
"$BIN" --version | head -1
echo "installed: $BIN"

#!/usr/bin/env bash
# Build the wave 1 image: boot sector + stage2 + kernel (with built-in programs).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.cargo/bin:$PATH"
TARGET=x86_64-unknown-none
BUILD="$ROOT/build"
PROG="$BUILD/programs"
mkdir -p "$PROG"

for tool in cargo objcopy as ld python3; do
  command -v "$tool" >/dev/null 2>&1 || { echo "missing tool: $tool" >&2; exit 1; }
done

USER_FLAGS="-C link-arg=-T$ROOT/arch/user.ld -C relocation-model=static -C code-model=small"
KERNEL_FLAGS="-C link-arg=-T$ROOT/arch/kernel.ld -C relocation-model=static -C code-model=small"

echo "[1/5] building user programs"
RUSTFLAGS="$USER_FLAGS" cargo build --release --offline --target "$TARGET" -p user -p gate-tests
for name in init isolation isolation-peer ipc ipc-peer cap cap-peer fs fs-stress fs-recover net api api-peer; do
  elf="$ROOT/target/$TARGET/release/$name"
  [ -f "$elf" ] || { echo "missing binary: $elf" >&2; exit 1; }
  objcopy -O binary "$elf" "$PROG/$name.bin"
done

echo "[2/5] building kernel"
RUSTFLAGS="$KERNEL_FLAGS" cargo build --release --offline --target "$TARGET" -p kernel
objcopy -O binary "$ROOT/target/$TARGET/release/kernel" "$BUILD/kernel.bin"

echo "[3/5] assembling boot sector and stage2"
as --32 arch/boot.s -o "$BUILD/boot.o"
ld -m elf_i386 -e _boot_start -Ttext 0x7C00 -o "$BUILD/boot.elf" "$BUILD/boot.o"
objcopy -O binary "$BUILD/boot.elf" "$BUILD/boot.bin"

as --32 arch/stage2.s -o "$BUILD/stage2.o"
ld -m elf_i386 -e _stage2_start -Ttext 0x8000 -o "$BUILD/stage2.elf" "$BUILD/stage2.o"
objcopy -O binary "$BUILD/stage2.elf" "$BUILD/stage2.bin"

echo "[4/5] packing image"
python3 - "$BUILD" <<'PY'
import sys, os

b = sys.argv[1]
boot = open(os.path.join(b, "boot.bin"), "rb").read()
stage2 = open(os.path.join(b, "stage2.bin"), "rb").read()
kernel = open(os.path.join(b, "kernel.bin"), "rb").read()

assert len(boot) == 512, f"boot sector must be 512 bytes, got {len(boot)}"
assert len(stage2) <= 32 * 512, f"stage2 too big: {len(stage2)} bytes (max 16384)"
assert len(kernel) <= 1024 * 512, f"kernel too big: {len(kernel)} bytes (max 524288)"

KSEC = 1024
img = bytearray(33 * 512 + KSEC * 512)
img[0:512] = boot
img[512:512 + len(stage2)] = stage2
img[33 * 512:33 * 512 + len(kernel)] = kernel
out = os.path.join(b, "wave1.img")
with open(out, "wb") as f:
    f.write(img)
print(f"image: {out} ({len(img)} bytes; kernel {len(kernel)}, stage2 {len(stage2)})")
PY

echo "[5/5] done: $BUILD/wave1.img"

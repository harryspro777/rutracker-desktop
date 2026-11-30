#!/usr/bin/env bash
# Build a source archive from the working tree and run makepkg.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
package_dir="$root/packaging"
pkgname="rutracker-desktop"
pkgver="$(awk -F'"' '/^version = / { print $2; exit }' "$root/Cargo.toml")"
tarball="$package_dir/$pkgname-$pkgver.tar.gz"

if ! command -v makepkg >/dev/null 2>&1; then
  echo "makepkg не найден. Установите base-devel (Arch Linux)." >&2
  exit 1
fi

if [[ -z "$pkgver" ]]; then
  echo "Не удалось определить версию из Cargo.toml" >&2
  exit 1
fi

stage="$(mktemp -d)"
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$stage/$pkgname-$pkgver"

tar -C "$root" \
  --exclude='./target' \
  --exclude='./.git' \
  --exclude='./packaging/*.tar.gz' \
  --exclude='./packaging/*.pkg.tar.zst' \
  --exclude='./packaging/pkg' \
  --exclude='./packaging/src' \
  -cf - . | tar -C "$stage/$pkgname-$pkgver" -xf -

tar -C "$stage" -czf "$tarball" "$pkgname-$pkgver"
echo "==> Исходный архив: $tarball"

cd "$package_dir"
args=(--force --cleanbuild)
if [[ "${1:-}" == "--install" ]]; then
  args+=(--install --noconfirm)
  shift
fi
exec makepkg "${args[@]}" "$@"

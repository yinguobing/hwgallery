#!/usr/bin/env bash
# 构建 hwgallery（云图库）的 Debian 安装包：dist/hwgallery_<version>_<arch>.deb
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
# 发布包不夹带构建机本地路径（cargo 依赖的 panic 位置信息里会含 $HOME/.cargo/...）
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build --remap-path-prefix=$(pwd)=/source"

CARGO="${CARGO:-cargo}"
pkg="hwgallery"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
arch="$(dpkg --print-architecture)"

"$CARGO" build --release

stage="$(mktemp -d)"
chmod 755 "$stage"
trap 'rm -rf "$stage"' EXIT

install -Dm755 target/release/hwgallery "$stage/usr/bin/hwgallery"
install -Dm644 packaging/hwgallery.desktop "$stage/usr/share/applications/hwgallery.desktop"
install -Dm644 packaging/copyright "$stage/usr/share/doc/hwgallery/copyright"
install -Dm644 LICENSE "$stage/usr/share/doc/hwgallery/LICENSE"
install -Dm644 third_party/libheif/COPYING "$stage/usr/share/doc/hwgallery/third_party/libheif/COPYING"
install -Dm644 third_party/libde265/COPYING "$stage/usr/share/doc/hwgallery/third_party/libde265/COPYING"
install -Dm644 README.md "$stage/usr/share/doc/hwgallery/README.md"
install -Dm644 assets/icon.svg "$stage/usr/share/icons/hicolor/scalable/apps/hwgallery.svg"
for icon in assets/icons/hicolor/*x*/apps/hwgallery.png; do
  size="$(basename "$(dirname "$(dirname "$icon")")")"
  install -Dm644 "$icon" "$stage/usr/share/icons/hicolor/$size/apps/hwgallery.png"
done

installed_size="$(du -sk "$stage" | cut -f1)"
install -d "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<CONTROL
Package: $pkg
Version: $version
Section: graphics
Priority: optional
Architecture: $arch
Maintainer: xiaohei <littleblack@claw.163.com>
Installed-Size: $installed_size
Depends: libc6, libstdc++6, libgcc-s1
Recommends: xdg-utils
Suggests: fonts-lxgw-wenkai
Description: 云图库 - 华为云图库只读客户端（个人自用，非官方）
 只读浏览华为云图库中的照片和视频，支持大图查看、
 HEIC 解码、原图下载与校验、EXIF 信息展示。
CONTROL

mkdir -p dist
out="dist/${pkg}_${version}_${arch}.deb"
dpkg-deb --root-owner-group -Zxz --build "$stage" "$out" >/dev/null
echo "built: $out"

#!/bin/sh
# Packs target/release/bru and target/release/bruno-rs, with their installer, into a zip file:
#
#   packaging/linux/package.sh [name of the version]
#
# Prints the path of the file. The version is the one of Cargo.toml and the commit if none is given.
set -eu
cd "$(dirname "$0")/../.."
version=${1:-}
if [ -z "$version" ]; then
  version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)-$(git rev-parse --short=10 HEAD)
fi
arch=$(uname -m)
name=bruno-rs-$version-linux-$arch
stage=target/package/$name
rm -rf "$stage" "$stage.zip"
mkdir -p "$stage"
cp target/release/bru target/release/bruno-rs LICENSE THIRD_PARTY.md "$stage"
cp packaging/linux/install.sh packaging/linux/README.txt packaging/linux/bruno-rs.desktop \
  packaging/linux/bruno-rs.png "$stage"
echo "$version" >"$stage/VERSION"
echo "$arch" >"$stage/ARCH"
chmod 755 "$stage/bru" "$stage/bruno-rs" "$stage/install.sh"
(cd target/package && zip -qr9 "$name.zip" "$name")
rm -r "$stage"
echo "target/package/$name.zip"

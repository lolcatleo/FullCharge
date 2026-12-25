#!/bin/sh
# Packs a built Linux binary: package.sh <binary> <output folder>
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$here/../..
binary=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
# The binary needs at least the glibc version of its newest symbol.
glibc=$(objdump -T "$binary" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -n 1)
[ -n "$glibc" ]
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Any distribution: unpack, then run it or install.sh.
tar=$work/fullcharge-$version
mkdir "$tar"
install -m755 "$binary" "$tar/fullcharge"
install -m755 "$here/install.sh" "$tar/"
install -m644 "$here/fullcharge.desktop" "$here/io.github.lolcatleo.fullcharge.policy" "$tar/"
install -m644 "$root/assets/icon.png" "$tar/fullcharge.png"
tar -C "$work" --owner=0 --group=0 -czf "$out/fullcharge-$version-linux-x86_64.tar.gz" "fullcharge-$version"

# Debian, Ubuntu, Mint and relatives.
deb=$work/deb
install -Dm755 "$binary" "$deb/usr/bin/fullcharge"
install -Dm644 "$here/fullcharge.desktop" "$deb/usr/share/applications/fullcharge.desktop"
install -Dm644 "$root/assets/icon.png" "$deb/usr/share/icons/hicolor/256x256/apps/fullcharge.png"
install -Dm644 "$root/assets/fonts/Inter-OFL.txt" "$deb/usr/share/doc/fullcharge/Inter-OFL.txt"
policy=$deb/usr/share/polkit-1/actions/io.github.lolcatleo.fullcharge.policy
mkdir -p "$(dirname "$policy")" "$deb/DEBIAN"
sed "s|@BIN@|/usr/bin|" "$here/io.github.lolcatleo.fullcharge.policy" > "$policy"
chmod 644 "$policy"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: fullcharge
Version: $version
Architecture: amd64
Maintainer: lolcat <lolcatleo@users.noreply.github.com>
Section: utils
Priority: optional
Homepage: https://github.com/lolcatleo/FullCharge
Depends: libc6 (>= $glibc), libgcc-s1, pkexec | policykit-1, systemd, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libwayland-client0, libwayland-egl1
Recommends: xdg-utils, libnotify-bin
Description: Plugged-in performance on battery
 Keeps a laptop running at full performance on battery. Stops at 10% battery
 and puts the original settings back.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "$out/fullcharge_${version}_amd64.deb" > /dev/null

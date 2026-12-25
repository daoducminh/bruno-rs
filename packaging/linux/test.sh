#!/bin/sh
# Tries the installer of a package: packaging/linux/test.sh <zip file>
set -eu
zip=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
unzip -q "$zip" -d "$work"
from=$(echo "$work"/bruno-rs-*)
# No sudo, no settings of the user, and a folder whose name needs quotes.
home="$work/a home"
mkdir "$home"
installer() { HOME=$home "$from/install.sh" --prefix "$home/.local" "$@" 2>&1; }
bin=$home/.local/bin

expect() {
  case $2 in
    *"$1"*) ;;
    *)
      printf 'Expected: %s\nFound: %s\n' "$1" "$2" >&2
      exit 1
      ;;
  esac
}
refuse() {
  wanted=$1
  shift
  if text=$(installer "$@"); then
    printf 'This should have failed: %s\n' "$*" >&2
    exit 1
  fi
  expect "$wanted" "$text"
}
version=$(cat "$from/VERSION")

echo "Another program with the same name stays"
mkdir -p "$bin"
echo original >"$bin/bru"
refuse "did not come from this script"
expect original "$(cat "$bin/bru")"
rm "$bin/bru"
refuse "was not installed" --uninstall

echo "First install"
expect "Installed bruno-rs $version" "$(installer)"
expect "bruno-rs" "$("$bin/bru" --version)"
expect "bruno-rs" "$("$bin/bruno-rs" --version)"
expect "Exec=\"$bin/bruno-rs\"" "$(cat "$home/.local/share/applications/bruno-rs.desktop")"
[ -s "$home/.local/share/icons/hicolor/128x128/apps/bruno-rs.png" ]
if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$home/.local/share/applications/bruno-rs.desktop"
fi

echo "The same version again"
expect "again" "$(installer)"

echo "Update, while the old program runs"
cp "$(command -v sleep)" "$bin/bru.new" && mv "$bin/bru.new" "$bin/bru"
"$bin/bru" 30 &
running=$!
echo 9.9.9-test >"$from/VERSION"
expect "from $version to 9.9.9-test" "$(installer)"
kill "$running"
expect "bruno-rs" "$("$bin/bru" --version)"

echo "An update that does not start changes nothing"
cp "$from/bruno-rs" "$work/good"
printf '#!/bin/sh\necho broken >&2\nexit 1\n' >"$from/bruno-rs"
echo 10.0.0-broken >"$from/VERSION"
refuse "nothing was changed"
expect "9.9.9-test" "$(cat "$home/.local/share/bruno-rs/VERSION")"
expect "bruno-rs" "$("$bin/bruno-rs" --version)"
cp "$work/good" "$from/bruno-rs"

echo "Nothing is left behind"
expect "Removed" "$(installer --uninstall)"
left=$(find "$home" -type f -o -type l)
[ -z "$left" ] || expect "no files" "$left"
echo "All good"

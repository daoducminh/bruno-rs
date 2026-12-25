#!/bin/sh
# Installs bruno-rs, or updates it when it is already there. Run it from the unpacked zip file:
#
#   ./install.sh                             for you alone, in ~/.local
#   sudo ./install.sh                        for everybody, in /usr/local
#   ./install.sh --prefix <folder>           somewhere else
#   ./install.sh --replace                   also when another program has one of the two names
#   ./install.sh --uninstall                 removes the programs again
#
# Settings and collections are never touched.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
programs="bru bruno-rs"

say() { printf '%s\n' "$*"; }
warn() { printf 'Note: %s\n' "$*" >&2; }
fail() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

prefix=
remove=
replace=
while [ $# -gt 0 ]; do
  case $1 in
    --prefix)
      [ $# -gt 1 ] && [ -n "$2" ] || fail "--prefix needs a folder"
      prefix=$2
      shift
      ;;
    --prefix=?*) prefix=${1#--prefix=} ;;
    --uninstall) remove=1 ;;
    --replace) replace=1 ;;
    -h | --help)
      sed -n '2,/^$/{/^#/s/^# \{0,1\}//p;}' "$0" | sed '$d'
      exit 0
      ;;
    *) fail "unknown option $1. See ./install.sh --help" ;;
  esac
  shift
done
if [ -z "$prefix" ]; then
  if [ "$(id -u)" = 0 ]; then
    prefix=/usr/local
  else
    prefix=${HOME:?is not set, so say where with --prefix}/.local
  fi
fi
case $prefix in
  /*) ;;
  *) prefix=$(pwd)/$prefix ;;
esac

bin=$prefix/bin
share=$prefix/share
own=$share/bruno-rs
entry=$share/applications/bruno-rs.desktop
icon=$share/icons/hicolor/128x128/apps/bruno-rs.png

refresh_menu() {
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$share/applications" 2>/dev/null || true
  fi
}

if [ -n "$remove" ]; then
  # Without this file the programs came from somewhere else, such as cargo.
  [ -f "$own/VERSION" ] || fail "bruno-rs was not installed in $prefix by this script"
  old=$(cat "$own/VERSION")
  for program in $programs; do rm -f "$bin/$program"; done
  rm -f "$entry" "$icon" "$own/VERSION" "$own/LICENSE" "$own/THIRD_PARTY.md"
  rmdir "$own" 2>/dev/null || true
  refresh_menu
  say "Removed bruno-rs $old from $prefix. Your settings and collections are still there."
  exit 0
fi

[ "$(uname -s)" = Linux ] || fail "this package is for Linux"
built_for=$(cat "$here/ARCH")
[ "$(uname -m)" = "$built_for" ] || fail "this package is for $built_for, and this computer is $(uname -m)"
for file in $programs VERSION LICENSE THIRD_PARTY.md bruno-rs.desktop bruno-rs.png; do
  [ -f "$here/$file" ] || fail "$file is missing. Unpack the whole zip file first"
done

new=$(cat "$here/VERSION")
old=
[ ! -f "$own/VERSION" ] || old=$(cat "$own/VERSION")

# Bruno's own command line program is called `bru` too, and npm puts it in the same places.
if [ -z "$old" ] && [ -z "$replace" ]; then
  for program in $programs; do
    if [ -e "$bin/$program" ] || [ -L "$bin/$program" ]; then
      fail "$bin/$program is there already and did not come from this script.
Choose another folder with --prefix, or run this again with --replace to overwrite it"
    fi
  done
fi

mkdir -p "$bin" "$own" "$(dirname "$entry")" "$(dirname "$icon")" 2>/dev/null && [ -w "$bin" ] && [ -w "$own" ] ||
  fail "you may not write to $prefix. Use sudo, or choose another folder with --prefix"

# A file is put next to the old one and then takes its place in one step. So a program that runs goes
# on, and nothing is half written when this stops.
put() {
  next=$2.new.$$
  trap 'rm -f "$next"' EXIT
  cp "$3" "$next"
  chmod "$1" "$next"
  mv -f "$next" "$2"
  trap - EXIT
}

# Tried from here first: an update that does not start must not replace one that does.
for program in $programs; do
  put 755 "$own/$program.try" "$here/$program"
  if ! problem=$("$own/$program.try" --version 2>&1); then
    rm -f "$own/$program.try"
    fail "$program does not start on this system, so nothing was changed:
$problem"
  fi
  rm -f "$own/$program.try"
done

for program in $programs; do put 755 "$bin/$program" "$here/$program"; done
put 644 "$own/LICENSE" "$here/LICENSE"
put 644 "$own/THIRD_PARTY.md" "$here/THIRD_PARTY.md"
put 644 "$icon" "$here/bruno-rs.png"
# The menu does not know the PATH of a shell, so it gets the whole path of the program, quoted as
# desktop entries want it.
quoted=$(printf '%s' "$bin/bruno-rs" | sed 's/[\\"`$]/\\\\&/g; s/%/%%/g')
while IFS= read -r line; do
  case $line in
    Exec=*) printf 'Exec="%s"\n' "$quoted" ;;
    *) printf '%s\n' "$line" ;;
  esac
done <"$here/bruno-rs.desktop" >"$own/entry.$$"
put 644 "$entry" "$own/entry.$$"
rm -f "$own/entry.$$"
put 644 "$own/VERSION" "$here/VERSION"
refresh_menu

if [ -z "$old" ]; then
  say "Installed bruno-rs $new in $prefix."
elif [ "$old" = "$new" ]; then
  say "Installed bruno-rs $new in $prefix again. It was there already."
else
  say "Updated bruno-rs in $prefix from $old to $new."
fi
say "  bruno-rs   the desktop app, also in the menu"
say "  bru        the command line program"

case :$PATH: in
  *:"$bin":*)
    for program in $programs; do
      found=$(command -v "$program" || true)
      [ "$found" = "$bin/$program" ] || warn "\`$program\` starts $found, which comes first in your PATH."
    done
    ;;
  *) warn "$bin is not in your PATH. Add this line to ~/.profile and log in again:
  export PATH=\"$bin:\$PATH\"" ;;
esac
# The window looks for these when it opens, so --version does not notice that they are missing.
if command -v ldconfig >/dev/null 2>&1 || [ -x /sbin/ldconfig ]; then
  known=$(PATH=$PATH:/sbin:/usr/sbin ldconfig -p 2>/dev/null || true)
  missing=
  for library in libGL.so.1 libxkbcommon-x11.so.0; do
    case $known in
      *"$library"*) ;;
      *) missing="$missing $library" ;;
    esac
  done
  [ -z "$known" ] || [ -z "$missing" ] || warn "the desktop app needs$missing. On Debian and Ubuntu:
  sudo apt install libgl1 libxkbcommon-x11-0"
fi

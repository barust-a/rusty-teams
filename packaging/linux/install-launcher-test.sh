#!/usr/bin/env bash
# Install a local, checksum-verified fixture through site/install.sh. GIO
# resolves TryExec and parses Exec just as it would for the menu entry.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home" XDG_DATA_HOME="$tmp/data" RELEASE="$tmp/release" RESULT="$tmp/result"
mkdir -p "$tmp/bin" "$RELEASE"
cat >"$RELEASE/teams" <<'STUB'
#!/bin/sh
printf '%s\n' "$0" >"$RESULT"
STUB
for arch in amd64 arm64; do
  tar czf "$RELEASE/rusty-teams-test-linux-$arch.tar.gz" -C "$RELEASE" teams
done
(cd "$RELEASE" && sha256sum ./*.tar.gz | sed 's| \./| |' >SHA256SUMS)
cat >"$tmp/bin/curl" <<'CURL'
#!/bin/sh
set -eu
while [ "$#" -gt 1 ]; do
  if [ "$1" = -o ]; then output=$2; shift; fi
  shift
done
case "$1" in
  */releases/latest)
    printf '"browser_download_url": "https://fixture.invalid/v1/%s"\n' \
      rusty-teams-test-linux-amd64.tar.gz rusty-teams-test-linux-arm64.tar.gz SHA256SUMS ;;
  https://fixture.invalid/v1/*) cp "$RELEASE/${1##*/}" "$output" ;;
  *) exit 1 ;;
esac
CURL
cat >"$tmp/bin/uname" <<'UNAME'
#!/bin/sh
if [ "${1:-}" = -m ]; then echo "$MACHINE"; else echo Linux; fi
UNAME
chmod +x "$tmp/bin/curl" "$tmp/bin/uname"
export PATH="$tmp/bin:$PATH"
# The punctuation is literal filename data.
# shellcheck disable=SC2016
for dirname in 'ordinary folder' 'A "quote" $price `tick` \test'; do
  prefix="$tmp/$dirname"
  MACHINE=x86_64 sh "$here/../../site/install.sh" --prefix "$prefix" | grep -Fx 'Checksum OK'
  rm -f "$RESULT"
  gio launch "$XDG_DATA_HOME/applications/rusty-teams.desktop"
  for ((i=0; i<100; i++)); do
    [[ -s "$RESULT" ]] && break
    sleep 0.05
  done
  [[ -f "$RESULT" && $(cat "$RESULT") = "$prefix/teams" ]] || { echo "wrong launch: $prefix" >&2; exit 1; }
done
echo "installed desktop launcher ok"

# Each processor gets its own file.
while read -r machine arch; do
  MACHINE=$machine sh "$here/../../site/install.sh" --prefix "$tmp/$machine" |
    grep -Fx "Downloading rusty-teams-test-linux-$arch.tar.gz"
done <<'MACHINES'
x86_64 amd64
aarch64 arm64
arm64 arm64
MACHINES
if MACHINE=riscv64 sh "$here/../../site/install.sh" --prefix "$tmp/riscv64" 2>/dev/null; then
  echo "installed on an unsupported processor" >&2
  exit 1
fi
echo "file for each processor ok"

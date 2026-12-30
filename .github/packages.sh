#!/usr/bin/env bash
# Make the .deb, .rpm and .apk of the command from a release archive for Linux, then
# install, try and remove each one in a container, and check that the shells complete it.
#
#   packages.sh ARCHIVE VERSION OUTPUT_DIR
#
# Needs nfpm, and docker or the program that $DOCKER names. The architecture is the one
# of this machine.
set -euo pipefail

archive="$(realpath "$1")"
export VERSION="$2"
mkdir -p "$3"
output="$(realpath "$3")"
config="$(realpath "$(dirname "$0")/nfpm.yaml")"
completion="$(realpath "$(dirname "$0")/completion.sh")"
docker="${DOCKER:-docker}"

case "$(uname -m)" in
  x86_64) export ARCH=amd64 ;;
  aarch64) export ARCH=arm64 ;;
  *) echo "no package for $(uname -m)" >&2; exit 1 ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
tar -xzf "$archive" -C "$work" --strip-components=1

# try FORMAT IMAGE LIST INSTALL REMOVE SHELLS: `$p` is the package in the commands. The
# image may leave out documentation when it installs, so the licences are looked for with
# LIST. SHELLS installs bash-completion, fish and zsh.
try() {
  local before after package
  before="$(ls "$output")"
  (cd "$work" && nfpm package --config "$config" --packager "$1" --target "$output/")
  after="$(ls "$output")"
  package="$(comm -13 <(echo "$before") <(echo "$after"))"
  test -n "$package"
  echo "== $package in $2"
  "$docker" run --rm -v "$output:/packages:ro" -v "$completion:/completion.sh:ro" \
    -e "p=/packages/$package" -e "VERSION=$VERSION" "$2" sh -euc "
      test \"\$($3 | grep -c 'usr/share/doc/demangler/LICENSE-')\" = 2
      $4
      test \"\$(demangler --version)\" = \"demangler \$VERSION\"
      test \"\$(demangler _ZN3Foo3barEv)\" = 'Foo::bar()'
      { $6; } >/dev/null
      sh /completion.sh
      $5
      test ! -e /usr/bin/demangler
    "
}

# shellcheck disable=SC2016 # `$p` is for the container.
{
  try deb docker.io/library/debian:stable-slim \
    'dpkg -c "$p"' 'dpkg -i "$p"' 'dpkg -r demangler' \
    'apt-get -qq update && apt-get -qq install bash-completion fish zsh'
  try rpm docker.io/library/fedora:latest \
    'rpm -qlp --nosignature "$p"' 'dnf -y --disablerepo="*" install "$p"' 'rpm -e demangler' \
    'dnf -qy install bash-completion fish zsh'
  try apk docker.io/library/alpine:latest \
    'tar -tzf "$p"' 'apk add --no-network --allow-untrusted "$p"' 'apk del demangler' \
    'apk add bash bash-completion fish zsh'
}

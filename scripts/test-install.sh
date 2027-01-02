#!/bin/sh
# Run on the archive's native platform. Keep all downloads and installs local.
set -eu
archive=${1:?expected an axiomc archive}
version=${2:?expected a release tag}
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
export fixture
export AXIOM_INSTALL_DIR="$fixture/install"
mkdir "$fixture/tools"
cp "$archive" "$fixture/"
cp "$archive.sha256" "$fixture/SHA256SUMS.txt"
cat >"$fixture/tools/curl" <<'FETCH'
#!/bin/sh
set -eu
test "$1" = -fsSL
test "$3" = -o
cp "$fixture/${2##*/}" "$4"
FETCH
chmod +x "$fixture/tools/curl"
export PATH="$fixture/tools:$PATH"

sh scripts/install.sh
binary="$AXIOM_INSTALL_DIR/axiomc"
test "$("$binary" --version)" = "axiomc ${version#v}"
"$binary" --help | grep -F 'axiomc init'
cp "$binary" "$fixture/original"
printf '%064d  %s\n' 0 "$(basename "$archive")" > "$fixture/SHA256SUMS.txt"
if sh scripts/install.sh >"$fixture/log" 2>&1; then
    echo "Installer accepted a checksum mismatch" >&2
    exit 1
fi
grep -F 'checksum mismatch' "$fixture/log"
cmp "$binary" "$fixture/original"

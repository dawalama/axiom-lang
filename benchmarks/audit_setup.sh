# Sourced by the three upstream audits. Always test the pinned tree, including
# when a local checkout has uncommitted changes or points to another branch.
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
CACHE="${AXIOM_UPSTREAM_CACHE:-/tmp}/${REPOSITORY##*/}"
if ! git -C "$CACHE" cat-file -e "$UPSTREAM_COMMIT^{commit}" 2>/dev/null; then
  CACHE="$WORK/repo"
  git clone --filter=blob:none --no-checkout "https://github.com/$REPOSITORY.git" "$CACHE"
fi
export UPSTREAM="$WORK/upstream" OUT_LIB="$WORK/lib" VECTORS="$WORK/vectors.txt"
mkdir "$UPSTREAM"
git -C "$CACHE" archive "$UPSTREAM_COMMIT" | tar -x -C "$UPSTREAM"
echo "Pinned upstream commit: $UPSTREAM_COMMIT"
shasum -a 256 "$ROOT/target/debug/axiomc"

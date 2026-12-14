#!/usr/bin/env bash
# Linux release runners prepare corresponding source before the Store job can publish.
set -euo pipefail
cd "$(dirname "$0")/.."
tag=${1:?Pass the tag from the Gizlet version action}
[[ $tag =~ ^v[0-9][0-9A-Za-z.+-]{0,63}$ ]] || exit 2
package=(dist/*-"${tag#v}"-aarch64-unknown-linux-gnu-lite.gzl)
[[ ${#package[@]} == 1 && -f ${package[0]} ]] || exit 1
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
out=$PWD/dist/gizlet-clash-$tag
project=$stage/gizlet-clash
core=$stage/mihomo
mkdir -p "$project/.cargo" "$core"
git archive HEAD | tar -xf - -C "$project"
# The version action changes this one tracked file in the runner's checkout.
cp gizlet.toml "$project/"
manifest=$PWD/Cargo.toml
(
    cd "$stage"
    cargo vendor --locked --manifest-path "$manifest" --versioned-dirs vendor > "$project/.cargo/config.toml"
    mv vendor "$project/"
)

archive=$stage/mihomo.tar.gz
curl -q --proto '=https' --fail --silent --show-error --location --max-time 180 \
    'https://codeload.github.com/MetaCubeX/mihomo/legacy.tar.gz/refs/tags/v1.19.35' -o "$archive"
printf '%s  %s\n' fcc9e0dfbd41a963c829bf2ae52d026c53c76f199e1995de32aa764f35c3d4f3 "$archive" | sha256sum -c -
tar -xzf "$archive" --strip-components=1 -C "$core"
cmp LICENSE "$core/LICENSE"
# Upstream replaces the empty CA file at build time. Preserve that exact input.
python3 -I - "${package[0]}" "$core/component/ca/ca-certificates.crt" <<'PY'
import hashlib, pathlib, re, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as package:
    binary = package.read('bin/mihomo')
if b'vcs.revision=af0c8cd6fe314e01cad8bb6bfbe3df717262a1a0\n' not in binary:
    sys.exit('Mihomo release and source revision differ')
bundle = re.search(rb'(?:-----BEGIN CERTIFICATE-----\n[A-Za-z0-9/=+\n]+-----END CERTIFICATE-----\n){20,}', binary)
if not bundle or hashlib.sha256(bundle[0]).hexdigest() != '27d413297de224e5934b43bc8232649295c8987ba71679f0259de8c665790698':
    sys.exit('Unexpected embedded CA bundle')
pathlib.Path(sys.argv[2]).write_bytes(bundle[0])
PY
GOWORK=off go -C "$core" mod vendor
GOWORK=off go -C "$core" mod verify
cp ASSETS.md "$out-NOTICE.md"
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$stage" \
    -cf - gizlet-clash mihomo | gzip -n > "$out-source.tar.gz"

# Clash — attribution and corresponding source

Copyright (C) 2026 Sid9017 and contributors. The original service, settings program, store text and artwork are licensed under GNU GPL version 3 only, without warranty. See [LICENSE](LICENSE) in the source or `licenses/GPL-3.0.txt` in the package.

## Artwork and Gizlet integrations

- The violet and pink double-slash logo is original artwork from the R36S design. `store/icon.svg` is the source. Re-export the opaque square with `rsvg-convert -o store/icon.png store/icon.svg` and check it at 512 and 64 pixels.
- The settings program loads raylib and Gizlet Sans from Gizlet OS Runtime 1. These files stay on the system.
- The input library is [gizlet/device-input v2.1.0](https://github.com/gizlet/device-input/tree/v2.1.0). `Cargo.lock` identifies the Rust dependencies. The package includes their license notices in `licenses/rust.txt`.
- Build scripts, contributor instructions and CI adapt conventions and templates from [gizlet/skill](https://github.com/gizlet/skill/tree/80a952f653df8349f39c9d5e82708fe6daf32ca2) and [Overeaten](https://github.com/gizlet/overeaten). These integrations and device-input use the MIT license reproduced below.

## Mihomo v1.19.35

`bin/mihomo` is the unmodified Linux ARM64 executable from [MetaCubeX's official release](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.35). Copyright belongs to MetaCubeX, the original Clash authors and their respective contributors. This project is independent of MetaCubeX. The engine is distributed under [GNU GPL version 3](https://github.com/MetaCubeX/mihomo/blob/v1.19.35/LICENSE). The package includes the full text in `licenses/GPL-3.0.txt`.

- Archive `mihomo-linux-arm64-v1.19.35.gz`, SHA-256 `c905e5b269be631c0b0335ea23e26693d168f01ffc6bedcd818f6e7fa86fcf94`.
- [Source revision af0c8cd6fe314e01cad8bb6bfbe3df717262a1a0](https://github.com/MetaCubeX/mihomo/tree/af0c8cd6fe314e01cad8bb6bfbe3df717262a1a0) includes `go.mod`, `go.sum`, the upstream notices, Makefile and [release recipe](https://github.com/MetaCubeX/mihomo/blob/v1.19.35/.github/workflows/build.yml).

## Get and rebuild the source

For each distributed `.gzl`, use `licenses/SOURCE.txt` or download `gizlet-clash-<tag>-source.tar.gz` from the [same GitHub release](https://github.com/Sid9017/gizlet-clash/releases). This contains `gizlet-clash/` with Rust sources, build and installation instructions, Store assets and vendored crates, plus `mihomo/` with Go sources, vendored modules and the CA bundle embedded by upstream. Third-party files retain their notices. The build tools themselves are separate.

To rebuild the engine from the `mihomo/` directory, use a compatible Go 1.26 toolchain. Upstream used [MetaCubeX Go](https://github.com/MetaCubeX/go) 1.26.12, refreshed `component/ca/ca-certificates.crt` during the build, and recorded its build time and Git state. The following rebuild uses the included CA file and module sources. Git stamping and toolchain differences can change binary hashes.

```sh
CGO_ENABLED=0 GOOS=linux GOARCH=arm64 GOARM64=v8.0 go build -mod=vendor \
  -tags with_gvisor -trimpath \
  -ldflags "-extldflags --static -X 'github.com/metacubex/mihomo/constant.Version=v1.19.35' -X 'github.com/metacubex/mihomo/constant.BuildTime=Sat Dec 12 09:31:11 UTC 2026' -w -s -buildid=" \
  -o mihomo .
```

From `gizlet-clash/`, install the Rust target with `rustup target add aarch64-unknown-linux-gnu`. Use Rust 1.88 or newer, Python 3.11 or newer, and Zig 0.15.2 when cross-linking. Run `./scripts/dev.sh package`. It verifies the official compressed core, fetched over HTTPS or supplied as an absolute `MIHOMO_ARCHIVE` path. For a modified engine, adapt the archive URL and digest in `scripts/pack.py` and the corresponding source inputs in `scripts/source.sh`. Install a package on the handheld with `gizlet install /path/to/package.gzl`.

## MIT License

Copyright (c) 2026 gizlet

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

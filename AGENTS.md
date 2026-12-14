# Clash

A Gizlet OS network service with a separate controller-first settings program. See [README.md](README.md) for setup and controls, and [ASSETS.md](ASSETS.md) for licensing and source distribution.

## Development

Run from the repository root. Use the committed `Cargo.lock`. Run `./scripts/dev.sh test` before committing and `./scripts/dev.sh package` after changes to the build, packaging, listing or assets.

| Command | Purpose |
| --- | --- |
| `./scripts/dev.sh build` | Build both Rust binaries for the host. |
| `./scripts/dev.sh run` | Launch settings with a host Mihomo executable at the absolute path `CLASH_CORE`. `CLASH_DEV_DIR` defaults to the ignored `state/` directory. Use a short, private absolute path for Unix sockets. |
| `./scripts/dev.sh test` | Run the host tests without a handheld. Use synthetic configurations only. |
| `./scripts/dev.sh package [aarch64-unknown-linux-gnu]` | Produce the ARM64 lite `.gzl` under `dist/`. Use Python 3.11+ (`PYTHON`), a native linker or Zig 0.15.2, and optionally a verified local `MIHOMO_ARCHIVE`. Cargo controls `CARGO_TARGET_DIR`. |

## Device contract

- Keep `io.github.sid9017.gizlet-clash`, the target, tier and private profile layout stable. Generate `manifest.json` from `gizlet.toml` under schema 2. Preserve `kind = "service"`, both executables, `bin/mihomo`, executable modes and `CHECKSUMS`. The settings program uses the OS runtime's raylib and Gizlet Sans.
- Keep configuration and snapshots in `GIZLET_STATE_DIR` with private permissions. Use `GIZLET_RUNTIME_DIR` only for transient files. Never collect credentials, uploaded configurations or raw engine output in logs, fixtures or packages. Keep the default listener on loopback. Only the service requests `CAP_NET_ADMIN`. Keep device-wide routing opt-in and independent of imported YAML. Run the isolated TUN tests for routing changes and verify dual-stack, SSH continuity and recovery on hardware before a stable release.
- Use the D-pad, confirm, back and hold-Y controls. Respect `GIZLET_LANG` and `GIZLET_SWAP_AB`, use Gizlet device input on Linux, and check both languages at 640×480, 1024×768 and a resized window. Test service lifetime separately from closing settings.

## Release

- Follow [gizlet/skill at 80a952f](https://github.com/gizlet/skill/tree/80a952f653df8349f39c9d5e82708fe6daf32ca2/skills/gizlet-dev) and run its `scripts/check-project.py` against this checkout. Keep the README, instructions, listing and licensing notices current. Never commit engine binaries.
- Pull requests test and package only. Every push to `main` publishes a dev release `<version>-dev.<run number>`. Keep `version` plain in Git. After device validation of installation, upgrade and removal, a `v<version>` tag on a commit in `main` publishes stable. Raise the plain version in a subsequent pull request.
- Keep the source and notice assets paired with both channels. When updating the engine, verify the binary and source archive digests, revision, embedded CA input and rebuild instructions. Check the attached source, Store `ready` and `listed` states, both localized search results and the installed service version before reporting a release.

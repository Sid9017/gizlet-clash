"""Assemble a Gizlet OS service package without staging user or build directories."""

import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
MIHOMO_VERSION = "v1.19.35"
ARCHIVE = f"mihomo-linux-arm64-{MIHOMO_VERSION}.gz"
ARCHIVE_SHA = "c905e5b269be631c0b0335ea23e26693d168f01ffc6bedcd818f6e7fa86fcf94"
URL = f"https://github.com/MetaCubeX/mihomo/releases/download/{MIHOMO_VERSION}/{ARCHIVE}"


def mihomo():
    # Hash exactly the bytes we decompress, including for an offline override.
    if path := os.environ.get("MIHOMO_ARCHIVE"):
        compressed = Path(path).read_bytes()
    else:
        compressed = subprocess.check_output([
            "curl", "-q", "--proto", "=https", "--fail", "--silent", "--show-error",
            "--location", "--max-time", "180", "--max-filesize", "33554432", URL,
        ])
    if hashlib.sha256(compressed).hexdigest() != ARCHIVE_SHA:
        sys.exit(f"SHA-256 mismatch for {ARCHIVE}")
    return gzip.decompress(compressed)


def service_manifest(spec, target):
    package, = spec["packages"]
    if (spec["kind"] != "service" or spec["runtime"] != 1
            or package["target"] != target or package["tier"] != "lite"
            or package["entry"] != "bin/clash-service"
            or package["settings"] != "bin/clash-settings"
            or package["capabilities"] != ["CAP_NET_ADMIN"]):
        sys.exit("Unexpected Gizlet service package, entry points or capabilities")
    if not re.fullmatch(r"[a-z0-9_-]+(?:\.[a-z0-9_-]+)+", spec["id"]) or not re.fullmatch(
            r"[0-9][0-9A-Za-z.+-]{0,63}", spec["version"]):
        sys.exit("Invalid Gizlet id or version")
    fields = ("kind", "runtime", "id", "name", "names", "version", "description", "descriptions", "color")
    manifest = {key: spec[key] for key in fields}
    manifest.update(schema=2, icon="icon.png")
    for field in ("target", "tier", "entry", "settings", "capabilities"):
        manifest[field] = package[field]
    return manifest


def rust_notices(metadata):
    # Include the notices from the actual locked sources, also for transitive crates.
    notices = []
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if package["id"] in metadata["workspace_members"]:
            continue
        folder = Path(package["manifest_path"]).parent
        files = sorted(p for p in folder.iterdir() if p.is_file() and not p.is_symlink()
                       and p.name.upper().startswith(("LICENSE", "COPYING", "NOTICE", "UNLICENSE")))
        if not files:
            sys.exit(f"No license found for {package['name']}")
        notices.append("{name} {version} ({license})\n".format(**package).encode())
        notices.extend(p.read_bytes() for p in files)
    return b"\n".join(notices)


def write_package(output, files):
    # Fixed order, timestamps and Unix modes, independent of checkout time or umask.
    checksums = "".join(f"{hashlib.sha256(files[name]).hexdigest()}  {name}\n" for name in sorted(files))
    files["CHECKSUMS"] = checksums.encode()
    output.parent.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        path = Path(tmp) / output.name
        with zipfile.ZipFile(path, "w", allowZip64=False) as archive:
            for name, data in sorted(files.items()):
                item = zipfile.ZipInfo(name)
                item.create_system = 3
                item.external_attr = (0o100755 if name.startswith("bin/") else 0o100644) << 16
                archive.writestr(item, data, compress_type=zipfile.ZIP_DEFLATED)
        path.replace(output)


def main(target):
    spec = tomllib.loads((ROOT / "gizlet.toml").read_text(encoding="utf-8"))
    manifest = service_manifest(spec, target)
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version=1", "--filter-platform", target,
    ], cwd=ROOT))
    release = Path(metadata["target_directory"]) / target / "release"
    tag = f"v{manifest['version']}"
    source = f"https://github.com/Sid9017/gizlet-clash/releases/download/{tag}/gizlet-clash-{tag}-source.tar.gz"
    files = {
        "manifest.json": (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode(),
        manifest["icon"]: (ROOT / spec["icon"]).read_bytes(),
        manifest["entry"]: (release / "clash-service").read_bytes(),
        manifest["settings"]: (release / "clash-settings").read_bytes(),
        "bin/mihomo": mihomo(),
        "licenses/GPL-3.0.txt": (ROOT / "LICENSE").read_bytes(),
        "licenses/NOTICE.md": (ROOT / "ASSETS.md").read_bytes(),
        "licenses/rust.txt": rust_notices(metadata),
        "licenses/SOURCE.txt": f"Corresponding source and build instructions for release {tag}\n{source}\n".encode(),
    }
    for name, data in files.items():
        if name.startswith("bin/") and (data[:7] != b"\x7fELF\x02\x01\x01" or data[18:20] != b"\xb7\0"):
            sys.exit(f"{name} is not an AArch64 little-endian ELF64 binary")
    output = ROOT / "dist" / "{id}-{version}-{target}-{tier}.gzl".format(**manifest)
    write_package(output, files)
    print(output)


if __name__ == "__main__":
    main(sys.argv[1])

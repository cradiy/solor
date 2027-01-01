"""Refresh catalogs present in the working directory as lucide/ or npm pack --ignore-scripts archives."""

import gzip
import hashlib
import json
from pathlib import Path
import tarfile


def write_catalog(collection, icons, license_text):
    directory = Path(__file__).parent / collection
    directory.mkdir(exist_ok=True)
    if license_text:
        (directory / "LICENSE").write_bytes(license_text)
    data = json.dumps(icons, sort_keys=True, separators=(",", ":")).encode("ascii")
    with gzip.GzipFile(directory / "icons.json.gz", "wb", compresslevel=6, mtime=0) as output:
        output.write(data)


def pack(collection, package, version, digest, prefix="package/icons/"):
    archive = Path(f"{package[1:].replace('/', '-')}-{version}.tgz")
    if not archive.is_file():
        return
    if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
        raise ValueError(f"Unexpected archive for {package}@{version}")
    license_text = None
    icons = {}
    with tarfile.open(archive, "r|gz") as files:
        for entry in files:
            if not entry.isfile():
                continue
            if entry.name == "package/LICENSE":
                license_text = files.extractfile(entry).read()
            if entry.name.startswith(prefix) and entry.name.endswith(".svg"):
                name = entry.name.removeprefix(prefix).removesuffix(".svg")
                icons[name] = files.extractfile(entry).read().decode("ascii")
    write_catalog(collection, icons, license_text)


lucide = Path("lucide")
if lucide.is_dir():
    files = list(lucide.rglob("*.svg"))
    icons = {path.stem: path.read_bytes().decode("ascii") for path in files}
    if not icons or len(icons) != len(files):
        raise ValueError("Expected Lucide SVGs with unique file names")
    write_catalog("lucide", icons, (lucide / "LICENSE").read_bytes())


pack("tabler", "@tabler/icons", "3.65.0",
     "7ca21e4205e8c343968c858f82d7990d1f0cb4ed4f81586ba3411d951966925e")
# Fluent's LICENSE comes from microsoft/fluentui-system-icons at the package's gitHead
# 953b27cf2619d09f10a700ab48f11f423140e1aa.
pack("fluent", "@fluentui/svg-icons", "1.1.348",
     "480f00b88a01e901091be5fe3dfa2aeece46d3ad31da68414327a7e6161b0183")
pack("material-symbols", "@material-symbols/svg-400", "0.51.0",
     "1309760a7a0593dc74b054aefa33e016839a6f6b07849741d269734631db93d7", "package/")

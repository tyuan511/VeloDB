"""Install the pinned uv executable in an Apple Silicon application bundle."""

import hashlib
import io
import pathlib
import sys
import urllib.request
import zipfile

URL = "https://files.pythonhosted.org/packages/5b/d6/78204b698ed27b425b9660105af4b388a379b0435ea2e77e783feca3f180/uv-0.13.10-py3-none-macosx_11_0_arm64.whl"
SHA256 = "2a9ff188b442419c7aadebc445fcc1f287b25f99af50fa6d563b90cc0047b7cf"

with urllib.request.urlopen(URL, timeout=120) as response:
    data = response.read()
if hashlib.sha256(data).hexdigest() != SHA256:
    raise ValueError("uv wheel checksum mismatch")
contents = pathlib.Path(sys.argv[1])
with zipfile.ZipFile(io.BytesIO(data)) as wheel:
    helper = contents / "Helpers" / "uv"
    helper.parent.mkdir(parents=True, exist_ok=True)
    helper.write_bytes(
        wheel.read(next(n for n in wheel.namelist() if n.endswith("/scripts/uv")))
    )
    helper.chmod(0o755)
    licenses = contents / "Resources" / "uv-licenses"
    licenses.mkdir(parents=True, exist_ok=True)
    for name in wheel.namelist():
        if "/licenses/" in name and not name.endswith("/"):
            (licenses / pathlib.Path(name).name).write_bytes(wheel.read(name))

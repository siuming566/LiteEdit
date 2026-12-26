"""Prepare the pinned build inputs for Windows x64 without running npm scripts."""
import base64
import hashlib
from pathlib import Path
import shutil
import tarfile
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parent / "upstream"
REVISION = "b0a88f1ae0e77a6c2f8c67a67ff4f514ab307a97"
PACKAGES = {
    "codicons": ("0.0.46-54", "TscdbBK+qTBVd2e3VWm5rlnlm0zG4PR8UpCeMaxBln62mgxYe7bkw8xn1neJPxzKw589qKBeHb8E/PCG9ul3BA=="),
    "ripgrep-universal": ("1.18.0", "kgrAVy1L/v/8erAjo+I720ifTf7o4rvYUwgsuEu97XAEBtPT9sk3HhcSgFpxMydvNmwdJtXo9/AVee7JjocTrg=="),
}


def fetch(url, dest, digest):
    with tempfile.TemporaryFile() as data:
        with urllib.request.urlopen(url, timeout=90) as response:
            shutil.copyfileobj(response, data)
        data.seek(0)
        algorithm = "sha256" if len(digest) == 32 else "sha512"
        if hashlib.file_digest(data, algorithm).digest() != digest:
            raise ValueError(f"Checksum mismatch for {url}")
        data.seek(0)
        with tarfile.open(fileobj=data) as archive:
            for member in archive:
                if member.isfile():
                    member.name = member.name.split("/", 1)[1]
                    archive.extract(member, dest, filter="data")


if __name__ == "__main__":
    if ROOT.exists():
        raise SystemExit("Use a clean checkout without an upstream directory.")
    with tempfile.TemporaryDirectory(dir=ROOT.parent) as temp:
        stage = Path(temp) / "inputs"
        fetch(f"https://codeload.github.com/microsoft/vscode/tar.gz/{REVISION}", stage,
              bytes.fromhex("F2028AA959CFB9416CA6A7F16AB79482AA67A9DD8FFF2C49138CC7AF35F1F7FA"))
        for name, (version, checksum) in PACKAGES.items():
            fetch(f"https://registry.npmjs.org/@vscode/{name}/-/{name}-{version}.tgz",
                  stage / "node_modules" / "@vscode" / name, base64.b64decode(checksum))
        stage.rename(ROOT)

# Refresh BBC Shell's offline BBC Skills distribution from one published release.
import base64
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

assets = Path(__file__).resolve().parents[1] / "crates/app/assets/bbc-skills"
lock = json.loads((assets / "release.json").read_text(encoding="utf-8"))
version = lock["version"]
with tempfile.TemporaryDirectory() as tmp:
    for name, integrity in lock["packages"].items():
        result = subprocess.check_output([
            shutil.which("npm"), "pack", f"@bbcsoftwarefactory/{name}@{version}",
            "--registry=https://registry.npmjs.org", "--ignore-scripts", "--json",
        ], cwd=tmp)
        archive = Path(tmp, json.loads(result)[0]["filename"]).read_bytes()
        digest = base64.b64encode(hashlib.sha512(archive).digest()).decode()
        if integrity != "sha512-" + digest:
            raise ValueError(f"Unexpected tarball for {name}")
        (assets / f"{name}.tgz").write_bytes(archive)
    for doc in ("LICENSE", "NOTICE"):
        data = subprocess.check_output([
            "gh", "api", f"repos/builberbot/bbc-skill-internals/contents/{doc}?ref=v{version}",
            "-H", "Accept: application/vnd.github.raw+json",
        ])
        (assets / doc).write_bytes(data)

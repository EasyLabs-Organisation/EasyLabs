"""Writes the exact versions and checksums of packages and of everything they need.

Usage: python lock.py <output> <name==version>...

Asks the package index once and installs nothing. The output is read by
`pip install --require-hashes`, which then takes these files and no others.
"""

import json
import subprocess
import sys

output, wanted = sys.argv[1], sys.argv[2:]
subprocess.run(
    [sys.executable, "-m", "pip", "install", "--dry-run", "--ignore-installed",
     "--only-binary=:all:", "--quiet", "--report", "report.json", *wanted],
    check=True,
)
with open("report.json", encoding="utf-8") as file:
    report = json.load(file)
lines = []
for package in report["install"]:
    name = package["metadata"]["name"]
    version = package["metadata"]["version"]
    checksum = package["download_info"]["archive_info"]["hashes"]["sha256"]
    lines.append(f"{name}=={version} --hash=sha256:{checksum}\n")
with open(output, "w", encoding="utf-8", newline="\n") as file:
    file.writelines(sorted(lines, key=str.lower))

#!/usr/bin/env python3
"""Reject optional dpkg tools that make the app bootstrap inconsistent."""

import re
import ssl
import sys
from pathlib import Path
from zipfile import ZipFile


def check_bootstrap(path: Path) -> None:
    with ZipFile(path) as archive:
        status = archive.read("var/lib/dpkg/status").decode("utf-8")
        # Fresh installs must carry a usable trust store before pkg/pd networking.
        trust = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        # Certificate comments include Unicode CA names; OpenSSL's cadata API
        # expects ASCII PEM blocks, while a normal cafile accepts those comments.
        pem = b"\n".join(re.findall(rb"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----",
                                   archive.read("etc/tls/cert.pem"), re.S))
        trust.load_verify_locations(cadata=pem.decode("ascii"))
        if not trust.cert_store_stats()["x509_ca"]:
            raise ValueError("Bootstrap CA bundle contains no trust anchors")
        if not archive.read("etc/tls/openssl.cnf"):
            raise ValueError("Bootstrap OpenSSL configuration is empty")
        # Terminal lookup must work on a fresh install without downloading data.
        for terminal in ("xterm", "xterm-256color"):
            entry = archive.read(f"share/terminfo/x/{terminal}")
            if len(entry) < 12 or entry[:2] not in (b"\x1a\x01", b"\x1e\x02"):
                raise ValueError(f"Missing or invalid bootstrap terminfo: {terminal}")
        stale_literals = (
            b"/data/data/com.termux",
            b'"com.termux.app.reload_style"',
            b'"com.termux.service_wake_lock"',
            b'"com.termux.service_wake_unlock"',
            b'"com.termux/com.termux.app.TermuxOpenReceiver"',
            b'"com.termux/com.termux.app.TermuxService"',
            b'"com.termux"',
            b"(com.termux;",
        )
        stale_entries = []
        for entry in archive.infolist():
            payload = archive.read(entry)
            if any(literal in payload for literal in stale_literals):
                stale_entries.append(entry.filename)
        if stale_entries:
            raise ValueError(f"Bootstrap contains stale com.termux runtime references: {sorted(set(stale_entries))}")

    packages = {}
    for paragraph in re.split(r"\n[ \t]*\n", status.strip()):
        fields = {}
        current = None
        for line in paragraph.splitlines():
            if line[:1].isspace() and current is not None:
                fields[current] += " " + line.strip()
            else:
                current, separator, value = line.partition(":")
                if not separator:
                    raise ValueError(f"Malformed package status line: {line!r}")
                fields[current] = value.strip()
        name = fields.get("Package")
        if not name or name in packages:
            raise ValueError(f"Missing or duplicate package name: {name!r}")
        packages[name] = fields

    for name in ("dpkg", "bash", "termux-tools"):
        if packages.get(name, {}).get("Status") != "install ok installed":
            raise ValueError(f"Required bootstrap package is not installed: {name}")

    excluded = {"dpkg-perl", "dpkg-scanpackages"}
    present = excluded.intersection(packages)
    if present:
        raise ValueError(f"Optional package-indexing tools in bootstrap: {sorted(present)}")

    for name, fields in packages.items():
        for field in ("Depends", "Pre-Depends"):
            for dependency in fields.get(field, "").split(","):
                alternatives = {
                    item.strip().split()[0].split(":")[0]
                    for item in dependency.split("|") if item.strip()
                }
                if alternatives and alternatives.issubset(excluded):
                    raise ValueError(f"{name} still requires an excluded tool: {dependency.strip()}")

    print(f"Checked {path}: {len(packages)} packages; optional dpkg indexing tools are absent")


if __name__ == "__main__":
    check_bootstrap(Path(sys.argv[1]) if len(sys.argv) > 1
                    else Path("custom-bootstrap/bootstrap-aarch64.zip"))

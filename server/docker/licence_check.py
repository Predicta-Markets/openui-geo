#!/usr/bin/env python3
"""Licence gate for the geo-server image (stdlib only; run by server/docker/licence-check.sh).

Reads the Rust crate metadata from `cargo metadata` and the Python package metadata read from the image,
evaluates each licence expression (SPDX-style: AND, OR, parentheses, `WITH` exceptions, `/` as OR) against
the allowed set, and writes a Markdown report. Exits 1 when any crate or package fails.

Allowed by default: MIT, BSD (2 or 3 clause), Apache-2.0, ISC. Other licences need a line in the exceptions
file (`LICENCE-ID reason`), and the reason is mandatory. OS packages from the base image are listed in the
report only; they are not gated.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

BASE_ALLOWED = {"MIT", "BSD", "BSD-2-Clause", "BSD-3-Clause", "Apache-2.0", "ISC"}

# Classifiers name a licence in words; these map them to SPDX ids for the rare package that has no expression.
CLASSIFIER_MAP = {
    "MIT License": "MIT",
    "BSD License": "BSD",
    "Apache Software License": "Apache-2.0",
    "ISC License (ISCL)": "ISC",
    "Mozilla Public License 2.0 (MPL 2.0)": "MPL-2.0",
    "Python Software Foundation License": "PSF-2.0",
}

TOKEN = re.compile(r"\(|\)|\bAND\b|\bOR\b|\bWITH\b|/|[A-Za-z0-9.+\-]+")


class ExpressionError(ValueError):
    pass


def evaluate(expression: str, allowed: set[str]) -> bool:
    """True when the licence expression is satisfied by the allowed set.

    AND binds tighter than OR. `X WITH Y` counts as X (the exception does not change the licence class).
    """
    tokens = TOKEN.findall(expression)
    pos = 0

    def peek() -> str | None:
        return tokens[pos] if pos < len(tokens) else None

    def take() -> str:
        nonlocal pos
        if pos >= len(tokens):
            raise ExpressionError(f"unexpected end of {expression!r}")
        token = tokens[pos]
        pos += 1
        return token

    def parse_or() -> bool:
        value = parse_and()
        while peek() in ("OR", "/"):
            take()
            rhs = parse_and()  # parse both sides even when the left one already passes
            value = value or rhs
        return value

    def parse_and() -> bool:
        value = parse_factor()
        while peek() == "AND":
            take()
            rhs = parse_factor()
            value = value and rhs
        return value

    def parse_factor() -> bool:
        token = take()
        if token == "(":
            value = parse_or()
            if take() != ")":
                raise ExpressionError(f"missing ) in {expression!r}")
            return value
        if token in ("AND", "OR", "WITH", "/", ")"):
            raise ExpressionError(f"unexpected {token!r} in {expression!r}")
        if peek() == "WITH":
            take()
            take()
        return token in allowed

    try:
        result = parse_or()
    except ExpressionError:
        return False
    return result and pos == len(tokens)


def load_exceptions(path: Path) -> dict[str, str]:
    exceptions: dict[str, str] = {}
    if not path.exists():
        return exceptions
    for number, raw in enumerate(path.read_text().splitlines(), start=1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split(None, 1)
        if len(parts) != 2 or not parts[1].strip():
            raise SystemExit(f"{path}:{number}: an exception needs a licence id and a reason")
        exceptions[parts[0]] = parts[1].strip()
    return exceptions


def python_expression(pkg: dict) -> str | None:
    if pkg.get("license_expression"):
        return pkg["license_expression"]
    license_text = (pkg.get("license") or "").strip()
    if license_text and "\n" not in license_text and len(license_text) <= 80:
        return license_text
    # Classifiers look like "License :: OSI Approved :: MIT License"; the last part names the licence.
    names = [c.split("::")[-1].strip() for c in pkg.get("classifiers", [])]
    mapped = [CLASSIFIER_MAP[n] for n in names if n in CLASSIFIER_MAP]
    if mapped:
        return " OR ".join(mapped)
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cargo", type=Path, required=True, help="output of cargo metadata --format-version 1")
    parser.add_argument("--python", type=Path, required=True, help="JSON list of the image's Python packages")
    parser.add_argument("--exceptions", type=Path, required=True)
    parser.add_argument("--os-packages", type=Path, help="dpkg list from the image; reported, not gated")
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()

    exceptions = load_exceptions(args.exceptions)
    allowed = BASE_ALLOWED | set(exceptions)

    crates = json.loads(args.cargo.read_text())["packages"]
    packages = json.loads(args.python.read_text())

    rows: list[tuple[str, str, str, str, bool]] = []
    for crate in crates:
        expression = crate.get("license") or ""
        ok = bool(expression) and evaluate(expression, allowed)
        rows.append(("Rust crate", crate["name"], crate["version"], expression or "(none)", ok))
    for pkg in packages:
        expression = python_expression(pkg) or ""
        ok = bool(expression) and evaluate(expression, allowed)
        rows.append(("Python package", pkg["name"], pkg["version"] or "", expression or "(none)", ok))

    failures = [r for r in rows if not r[4]]
    used_exceptions = sorted({lic for r in rows if r[4] for lic in exceptions if re.search(rf"\b{re.escape(lic)}\b", r[3])})
    os_packages: list[str] = []
    if args.os_packages and args.os_packages.exists():
        os_packages = [line for line in args.os_packages.read_text().splitlines() if line.strip()]

    lines = [
        "# Licence report",
        "",
        f"Allowed: {', '.join(sorted(BASE_ALLOWED))}. Exceptions: {len(exceptions)}.",
        f"Checked: {len(crates)} Rust crates, {len(packages)} Python packages. Failures: {len(failures)}.",
        "",
        "## Exceptions",
        "",
        "| Licence | Reason |",
        "| --- | --- |",
    ]
    lines += [f"| {lic} | {reason} |" for lic, reason in sorted(exceptions.items())]
    lines += ["", "Exceptions that cover at least one package: " + (", ".join(used_exceptions) or "none"), ""]
    if failures:
        lines += ["## Failures", "", "| Kind | Package | Version | Licence |", "| --- | --- | --- | --- |"]
        lines += [f"| {k} | {n} | {v} | {e} |" for k, n, v, e, _ in failures]
        lines.append("")
    lines += ["## All packages", "", "| Kind | Package | Version | Licence | Verdict |", "| --- | --- | --- | --- | --- |"]
    lines += [f"| {k} | {n} | {v} | {e} | {'ok' if ok else 'FAIL'} |" for k, n, v, e, ok in rows]
    lines += ["", f"## OS packages from the base image (not gated): {len(os_packages)}", ""]
    lines += [f"- {line}" for line in os_packages]
    args.report.write_text("\n".join(lines) + "\n")

    print(f"licence check: {len(rows)} checked, {len(failures)} failing; report: {args.report}")
    for kind, name, version, expression, _ in failures:
        print(f"  FAIL {kind} {name} {version}: {expression}", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())

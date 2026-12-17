"""Checks the sidecar applies before TiTiler sees a request.

Two rules: a source must sit under an allowed prefix (after symlinks and `..` are resolved),
and an expression may contain only band references, numbers, `+ - * / ( )` and spaces.
geo-server applies the same token rules first; this is the second line of defence.
"""

from __future__ import annotations

import re
from collections.abc import Sequence
from pathlib import Path

from fastapi import HTTPException

MAX_EXPRESSION_LENGTH = 200

_TOKEN = re.compile(r"\s*(?:(?P<band>b[0-9]+)|(?P<number>[0-9]+(?:\.[0-9]+)?)|(?P<op>[-+*/()]))\s*")

S3_PREFIX = "s3://"


def bad_request(message: str) -> HTTPException:
    return HTTPException(status_code=400, detail=message)


def check_expression(expression: str) -> None:
    """Accept only band references, numbers, arithmetic operators and parentheses."""
    if len(expression) > MAX_EXPRESSION_LENGTH:
        raise bad_request("Expression is too long.")
    position = 0
    seen_token = False
    while position < len(expression):
        match = _TOKEN.match(expression, position)
        if match is None or match.end() == position:
            raise bad_request("Expression contains a token that is not allowed.")
        if match.group(0).strip():
            seen_token = True
        position = match.end()
    if not seen_token:
        raise bad_request("Expression is empty.")
    compact = re.sub(r"\s+", "", expression)
    if "**" in compact or "//" in compact:
        # Each `*` or `/` is an allowed token, but doubled they mean power or floor division.
        raise bad_request("Expression contains a token that is not allowed.")


def resolve_source(url: str, prefixes: Sequence[str]) -> str:
    """Return the source to read, or raise 400 when it is outside the allow-list.

    `prefixes` holds resolved local directories and `s3://` prefixes. A local source must be an
    absolute path whose resolved location lies under one of the local prefixes. An `s3://`
    source must start with one of the `s3://` prefixes. Any other scheme is refused.
    """
    if url.startswith(S3_PREFIX):
        if any(url.startswith(prefix) for prefix in prefixes if prefix.startswith(S3_PREFIX)):
            return url
        raise bad_request("Source is not under an allowed prefix.")
    if "://" in url or "\x00" in url:
        raise bad_request("Source must be a local path or an allowed s3:// URL.")
    try:
        candidate = Path(url)
        if not candidate.is_absolute():
            raise bad_request("Source must be an absolute path.")
        resolved = candidate.resolve(strict=False)
    except (OSError, ValueError) as exc:
        raise bad_request("Source path is not valid.") from exc
    for prefix in prefixes:
        if prefix.startswith(S3_PREFIX):
            continue
        root = Path(prefix)
        if resolved == root or resolved.is_relative_to(root):
            return str(resolved)
    raise bad_request("Source is not under an allowed prefix.")


def resolve_prefixes(entries: Sequence[str]) -> list[str]:
    """Normalise the configured allow-list: local directories are resolved once at startup."""
    resolved: list[str] = []
    for entry in entries:
        entry = entry.strip()
        if not entry:
            continue
        if entry.startswith(S3_PREFIX):
            resolved.append(entry)
        else:
            resolved.append(str(Path(entry).resolve(strict=False)))
    return resolved

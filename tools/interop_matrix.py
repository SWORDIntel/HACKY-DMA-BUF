#!/usr/bin/env python3
"""Validate evidence-scoped GPU interop records and produce a Markdown matrix.

No GPU access, privileged inspection, network operations, or third-party packages.
Records are assertions supplied by contributors, not measurements performed here.
"""

import argparse
from datetime import date
import json
from pathlib import Path
import sys

SCHEMA_VERSION = 1
ENUMS = {
    "session": {"x11", "wayland", "headless", "unknown"},
    "transport": {"dmabuf", "opaque_fd_gl", "memory", "unknown"},
    "scope": {"capability-probe", "gtk-handoff", "terminal-launch", "compositor-presentation"},
    "outcome": {"pass", "fail", "inconclusive", "untested"},
}
STRINGS = ("id", "date", "gpu", "driver", "session", "compositor", "consumer", "transport", "scope", "outcome")


def validate_record(record, source):
    """Return validated record or raise ValueError with source context."""
    if not isinstance(record, dict):
        raise ValueError(f"{source}: expected a JSON object")
    if type(record.get("schema_version")) is not int or record["schema_version"] != SCHEMA_VERSION:
        raise ValueError(f"{source}: schema_version must be {SCHEMA_VERSION}")
    for key in STRINGS:
        if not isinstance(record.get(key), str) or not record[key].strip():
            raise ValueError(f"{source}: {key} must be a nonempty string")
        if len(record[key]) > 256 or "\n" in record[key] or "\r" in record[key]:
            raise ValueError(f"{source}: {key} must be a single line of at most 256 characters")
    try:
        parsed = date.fromisoformat(record["date"])
    except ValueError as exc:
        raise ValueError(f"{source}: invalid date: {record['date']}") from exc
    if parsed.isoformat() != record["date"]:
        raise ValueError(f"{source}: date must use YYYY-MM-DD")
    for key, values in ENUMS.items():
        if record[key] not in values:
            raise ValueError(f"{source}: {key} must be one of {', '.join(sorted(values))}")
    evidence = record.get("evidence")
    if not isinstance(evidence, list) or any(not isinstance(v, str) or not v.strip() for v in evidence):
        raise ValueError(f"{source}: evidence must be a list of nonempty reference strings")
    if any("\n" in ref or "\r" in ref or len(ref) > 2048 for ref in evidence):
        raise ValueError(f"{source}: evidence references must be single-line and at most 2048 characters")
    if record["outcome"] in {"pass", "fail"} and not evidence:
        raise ValueError(f"{source}: pass/fail requires at least one evidence reference")
    if "notes" in record and not isinstance(record["notes"], str):
        raise ValueError(f"{source}: notes must be a string")
    return record


def load_records(paths):
    """Read one JSON object per file; no implicit record or evidence discovery."""
    results = []
    seen = set()
    for path in sorted(map(Path, paths)):
        try:
            record = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, UnicodeError, json.JSONDecodeError) as exc:
            raise ValueError(f"{path}: unable to read JSON: {exc}") from exc
        record = validate_record(record, str(path))
        if record["id"] in seen:
            raise ValueError(f"{path}: duplicate record id: {record['id']}")
        seen.add(record["id"])
        results.append(record)
    return sorted(results, key=lambda record: (record["date"], record["id"]))


def markdown_cell(value):
    return str(value).replace("\\", "\\\\").replace("|", "\\|").replace("\r", " ").replace("\n", " ")


def to_markdown(records):
    cols = ("date", "gpu", "driver", "session", "compositor", "transport", "scope", "outcome")
    header = "| " + " | ".join(cols) + " |"
    rule = "| " + " | ".join("---" for _ in cols) + " |"
    lines = ["# Hardware interoperability evidence matrix", "", "Generated from evidence-scoped records; a passing handoff does not prove end-to-end zero-copy or compositor compatibility.", "", header, rule]
    for record in records:
        lines.append("| " + " | ".join(markdown_cell(record[k]) for k in cols) + " |")
    lines.extend(["", "## Evidence", ""])
    for record in records:
        lines.extend([f"**{markdown_cell(record['id'])}** — {markdown_cell(record.get('notes', ''))}", ""])
        for ref in record["evidence"]:
            lines.append("- " + markdown_cell(ref))
        if not record["evidence"]:
            lines.append("- No measurement recorded (not a validated success).")
        lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("records", nargs="+", metavar="RECORD.json", help="Explicit evidence record files")
    parser.add_argument("--format", choices=("markdown", "json"), default="markdown")
    parser.add_argument("--check", action="store_true", help="Validate without rendering a matrix")
    args = parser.parse_args(argv)
    try:
        records = load_records(args.records)
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    if args.check:
        print(f"validated {len(records)} evidence record(s)")
    elif args.format == "json":
        print(json.dumps(records, indent=2, ensure_ascii=False))
    else:
        print(to_markdown(records), end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())

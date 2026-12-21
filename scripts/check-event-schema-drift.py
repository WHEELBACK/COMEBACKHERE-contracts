#!/usr/bin/env python3
"""Check that every event emitted across all contracts is documented in
docs/event-schema.md, and that every documented event exists in source.

Covers all contracts under contracts/*/src:
  access-control, compliance, dispute-resolver, escrow-vault, event-emitter,
  fee-manager, invoice, recovery-manager, role-manager, settlement-workflow,
  storage-layout, time-lock, treasury

Usage:
    python3 scripts/check-event-schema-drift.py

Exit codes:
    0  — schema matches source
    1  — drift detected (details on stderr)
"""
import argparse
import re
import sys
from pathlib import Path

# ── Constants emitted by helper/utility symbols that are not event names ──────
# Symbol::new calls used for storage keys, role identifiers, etc. that share
# the same syntactic form as event topics but are not event emissions.
SYMBOL_ALLOWLIST: set[str] = set()

# ── All contracts to scan ─────────────────────────────────────────────────────
CONTRACT_NAMES = [
    "access-control",
    "compliance",
    "dispute-resolver",
    "escrow-vault",
    "event-emitter",
    "fee-manager",
    "invoice",
    "recovery-manager",
    "role-manager",
    "settlement-workflow",
    "storage-layout",
    "time-lock",
    "treasury",
]


def collect_source_events(contracts_root: Path, contract_names: list[str]) -> set[str]:
    """Return every string passed as the second arg to Symbol::new(...) across
    all .rs files under the given contract source directories.

    The pattern matches both single-argument and two-argument publish() calls:
        Symbol::new(env, "event_name")
    """
    events: set[str] = set()
    for name in contract_names:
        src_root = contracts_root / name / "src"
        if not src_root.exists():
            # Some contracts may have a flat layout; fall back to rglob from root.
            src_root = contracts_root / name
        for path in src_root.rglob("*.rs"):
            text = path.read_text()
            events.update(re.findall(r'Symbol::new\([^,]+,\s*"([^"]+)"\)', text))
    return events - SYMBOL_ALLOWLIST


def collect_documented_events(schema_path: Path) -> set[str]:
    """Return every event name from the backtick-quoted first column of table
    rows in docs/event-schema.md.

    A row is recognised when:
    - It has at least 5 pipe-separated parts.
    - parts[1] starts with a backtick (the event-name column).
    - parts[2] starts with "`(" (the topics column).
    """
    events: set[str] = set()
    for line in schema_path.read_text().splitlines():
        parts = [p.strip() for p in line.split("|")]
        if len(parts) >= 5 and parts[1].startswith("`") and parts[2].startswith("`("):
            events.add(parts[1].strip("`"))
    return events


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--contracts",
        nargs="+",
        default=CONTRACT_NAMES,
        help="Contract directory names to scan (default: all)",
    )
    parser.add_argument(
        "--schema",
        default="docs/event-schema.md",
        help="Path to the event schema markdown file",
    )
    args = parser.parse_args()

    contracts_root = Path("contracts")
    schema_path = Path(args.schema)

    if not contracts_root.exists():
        print(
            "error: 'contracts/' directory not found — run from the workspace root",
            file=sys.stderr,
        )
        return 1

    if not schema_path.exists():
        print(f"error: schema file not found: {schema_path}", file=sys.stderr)
        return 1

    source_events = collect_source_events(contracts_root, args.contracts)
    documented_events = collect_documented_events(schema_path)

    missing = sorted(source_events - documented_events)
    stale = sorted(documented_events - source_events)

    if missing or stale:
        if missing:
            print(
                "Events emitted in source but missing from docs/event-schema.md:",
                file=sys.stderr,
            )
            for event in missing:
                print(f"  - {event}", file=sys.stderr)
        if stale:
            print(
                "Events documented in docs/event-schema.md but not found in source:",
                file=sys.stderr,
            )
            for event in stale:
                print(f"  - {event}", file=sys.stderr)
        return 1

    checked = ", ".join(args.contracts)
    print(
        f"event schema matches source ({len(source_events)} events across: {checked})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())

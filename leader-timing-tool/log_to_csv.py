#!/usr/bin/env python3
"""Export slot duration, remaining leader-window time, and its change to CSV."""

import argparse
import csv
from datetime import datetime, timezone
from pathlib import Path
import re
import sys


ANSI_ESCAPE = re.compile(r"\x1b\[[0-9;]*m")
LOG_ENTRY = re.compile(
    r"^\[(?P<timestamp>\S+)\s+[^\]]+\]\s+"
    r"leader_window_estimate\s+(?P<message>.*)$"
)
EPOCH = datetime(1970, 1, 1, tzinfo=timezone.utc)
FIELDS = [
    "slot_id",
    "estimated_slot_duration_ms",
    "remaining_window_ms",
    "remaining_window_ms_delta",
]


def field(message, name):
    """Read a plain value or a Rust Option, without matching nested slot: fields."""
    match = re.search(
        rf"(?<!\w){re.escape(name)}=(?:Some\(([^)]*)\)|(None)\b|(\S+))",
        message,
    )
    if match is None or match.group(2) is not None:
        return None
    return match.group(1) if match.group(1) is not None else match.group(3)


def integer_field(message, name):
    value = field(message, name)
    return int(value) if value is not None else None


def timestamp_ms(timestamp):
    # Microsecond precision is sufficient for whole milliseconds. Avoid floats
    # so timestamps near a millisecond boundary are not rounded up.
    instant = datetime.fromisoformat(timestamp.replace("Z", "+00:00"))
    if instant.tzinfo is None:
        raise ValueError("log timestamp must include a timezone")
    elapsed = instant - EPOCH
    return (elapsed.days * 86400 + elapsed.seconds) * 1000 + elapsed.microseconds // 1000


def parse_line(line):
    match = LOG_ENTRY.match(ANSI_ESCAPE.sub("", line))
    if match is None:
        return None

    message = match.group("message")
    now_ms = timestamp_ms(match.group("timestamp"))
    end_ms = integer_field(message, "leader_window_end_ms")

    return integer_field(message, "window_start_slot"), {
        "slot_id": integer_field(message, "slot"),
        "estimated_slot_duration_ms": integer_field(message, "duration_ms"),
        # Negative values show an already expired estimated deadline.
        "remaining_window_ms": end_ms - now_ms if end_ms is not None else None,
        "remaining_window_ms_delta": None,
    }


def main():
    folder = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", nargs="?", type=Path, default=folder / "err.txt")
    parser.add_argument("output", nargs="?", type=Path, help="Defaults to INPUT with a .csv suffix")
    args = parser.parse_args()
    output = args.output if args.output is not None else args.input.with_suffix(".csv")
    if args.input.resolve() == output.resolve():
        parser.error("input and output must be different files")

    count = 0
    malformed = 0
    previous = None
    try:
        with args.input.open(encoding="utf-8") as source, output.open(
            "w", newline="", encoding="utf-8"
        ) as destination:
            writer = csv.DictWriter(destination, fieldnames=FIELDS)
            writer.writeheader()
            for line_number, line in enumerate(source, 1):
                try:
                    parsed = parse_line(line)
                except ValueError as error:
                    print(f"Line {line_number}: {error}", file=sys.stderr)
                    malformed += 1
                    previous = None
                    continue
                if parsed is None:
                    continue
                window_start_slot, row = parsed
                remaining = row["remaining_window_ms"]
                if (
                    previous is not None
                    and window_start_slot is not None
                    and window_start_slot == previous[0]
                    and remaining is not None
                    and previous[1] is not None
                ):
                    row["remaining_window_ms_delta"] = remaining - previous[1]
                previous = (window_start_slot, remaining)
                writer.writerow(row)
                count += 1
    except OSError as error:
        parser.exit(1, f"{error}\n")

    print(f"Wrote {count} rows to {output}", file=sys.stderr)
    if malformed:
        parser.exit(1, f"Skipped {malformed} malformed timing records.\n")
    if count == 0:
        parser.exit(1, "No matching timing records found.\n")


if __name__ == "__main__":
    main()

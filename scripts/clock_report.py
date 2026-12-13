"""Reduce journalctl JSON to adjacent same-boot clock differences, in microseconds."""
from datetime import datetime, timezone
import json
import sys

JUMP_US = 2_000_000


def micros(record, name):
    value = record[name]
    if not isinstance(value, str) or not (value.isascii() and value.isdecimal()):
        raise ValueError
    return int(value)


def utc(timestamp):
    seconds, fraction = divmod(timestamp, 1_000_000)
    return datetime.fromtimestamp(seconds, timezone.utc).strftime("%Y-%m-%dT%H:%M:%S") + f".{fraction:06d}Z"


def summarize(rows):
    result = dict(records=0, pairs=0, boot_changes=0, out_of_order=0, jumps=0,
                  jump_threshold_us=JUMP_US, max_monotonic_gap_us=None, largest_difference=None)
    previous = None
    for row in rows:
        record = json.loads(row)
        boot = record["_BOOT_ID"]
        if not isinstance(boot, str) or not boot:
            raise ValueError
        wall = micros(record, "__REALTIME_TIMESTAMP")
        mono = micros(record, "__MONOTONIC_TIMESTAMP")
        result["records"] += 1
        if previous:
            old_boot, old_wall, old_mono = previous
            if boot != old_boot:
                result["boot_changes"] += 1
            elif mono < old_mono:
                result["out_of_order"] += 1
            else:
                elapsed = mono - old_mono
                delta = wall - old_wall - elapsed
                result["pairs"] += 1
                result["max_monotonic_gap_us"] = max(elapsed, result["max_monotonic_gap_us"] or 0)
                result["jumps"] += abs(delta) >= JUMP_US
                largest = result["largest_difference"]
                if not largest or abs(delta) > abs(largest["difference_us"]):
                    result["largest_difference"] = dict(
                        before=utc(old_wall), after=utc(wall), wall_us=wall - old_wall,
                        monotonic_us=elapsed, difference_us=delta,
                    )
        previous = boot, wall, mono
    if not result["pairs"]:
        raise ValueError
    return result


def main():
    try:
        report = summarize(sys.stdin)
    except (KeyError, ValueError, TypeError, OSError, OverflowError, RecursionError):
        print("Insufficient or invalid journal timestamps. Check the window and JSON fields.",
              file=sys.stderr)
        return 2
    print(json.dumps(report))
    return 0


if __name__ == "__main__":
    sys.exit(main())

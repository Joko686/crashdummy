"""Turns readings.csv into readings.json, which is complete or not there at all."""

import csv
import json
import os
import sys

with open("readings.csv", encoding="utf-8", newline="") as source:
    rows = list(csv.DictReader(source))

try:
    with open("readings.json.tmp", "w", encoding="utf-8") as draft:
        json.dump(rows, draft, indent=1)
    os.replace("readings.json.tmp", "readings.json")
except OSError as error:
    sys.exit(f"cannot write readings.json: {error}")

print(f"{len(rows)} readings converted")

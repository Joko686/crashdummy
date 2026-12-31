"""Turns readings.csv into readings.json."""

import csv
import json

with open("readings.csv", encoding="utf-8", newline="") as source:
    rows = list(csv.DictReader(source))

with open("readings.json", "w", encoding="utf-8") as target:
    json.dump(rows, target, indent=1)

print(f"{len(rows)} readings converted")

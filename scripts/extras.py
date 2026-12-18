#!/usr/bin/env python3
"""Builds the small extra data files the site loads next to gp.json.

    extras.py GP_JSON GCAT_TSV STATIONS_JSON LAUNCHES_JSON OUT_DIR

Inputs (downloaded by the Pages workflow):
  GP_JSON        CelesTrak GP elements (only these objects get physical data)
  GCAT_TSV       Jonathan McDowell's GCAT satcat.tsv (CC-BY 4.0)
  STATIONS_JSON  Launch Library 2 /spacestation/?status=1&mode=detailed
  LAUNCHES_JSON  Launch Library 2 /launch/upcoming/?mode=list

Outputs in OUT_DIR:
  physical.json  {"25544": [mass_kg, length_m, diameter_m, span_m, "shape"], ...}
  crew.json      {"25544": [{"name": ..., "role": ..., "expedition": ...}], ...}
  launches.json  [{"name", "net", "provider", "pad", "location", "status"}, ...]

Any input may be missing or broken: that output is then skipped, and the
workflow keeps the live site's copy. Standard library only.
"""

import json
import sys
from pathlib import Path

# Launch Library station names to the NORAD ID of the object we draw.
STATION_IDS = {"International Space Station": 25544, "Tiangong space station": 48274}
MAX_LAUNCHES = 12


def number(text):
    """GCAT numbers: blank or '-' is unknown, '?' flags may trail."""
    text = text.strip().rstrip("?").strip()
    try:
        value = float(text)
    except ValueError:
        return None
    return value if value > 0 else None


def physical(gp_path, gcat_path):
    wanted = {int(o["NORAD_CAT_ID"]) for o in json.loads(Path(gp_path).read_text())}
    header, out = None, {}
    for line in Path(gcat_path).read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("#JCAT"):
            header = line[1:].split("\t")
            continue
        if line.startswith("#") or header is None:
            continue
        row = dict(zip(header, line.split("\t")))
        try:
            norad = int(row["Satcat"])
        except (KeyError, ValueError):
            continue
        if norad not in wanted:
            continue
        mass = number(row.get("TotMass", "")) or number(row.get("Mass", ""))
        dims = [number(row.get(k, "")) for k in ("Length", "Diameter", "Span")]
        shape = row.get("Shape", "").strip()
        if mass or any(dims):
            out[str(norad)] = [mass, *dims, shape if shape not in ("", "-") else None]
    return out


def crew(stations_path):
    out = {}
    for station in json.loads(Path(stations_path).read_text())["results"]:
        norad = STATION_IDS.get(station.get("name"))
        if norad is None:
            continue
        people = []
        for expedition in station.get("active_expeditions", []):
            for member in expedition.get("crew", []):
                people.append({
                    "name": member["astronaut"]["name"],
                    "role": (member.get("role") or {}).get("role", ""),
                    "expedition": expedition.get("name", ""),
                })
        out[str(norad)] = people
    return out


def launches(launches_path):
    out = []
    for launch in json.loads(Path(launches_path).read_text())["results"]:
        if (launch.get("status") or {}).get("abbrev") in ("Success", "Failure", "Partial Failure"):
            continue  # just happened; the list sometimes still has it
        out.append({
            "name": launch.get("name", ""),
            "net": launch.get("net", ""),
            "provider": launch.get("lsp_name") or "",
            "pad": launch.get("pad") or "",
            "location": launch.get("location") or "",
            "status": (launch.get("status") or {}).get("abbrev", ""),
        })
    return out[:MAX_LAUNCHES]


def main(gp, gcat, stations, upcoming, out_dir):
    out = Path(out_dir)
    jobs = [
        ("physical.json", lambda: physical(gp, gcat)),
        ("crew.json", lambda: crew(stations)),
        ("launches.json", lambda: launches(upcoming)),
    ]
    failed = 0
    for name, build in jobs:
        try:
            data = build()
        except Exception as error:  # noqa: BLE001 - report and keep going
            print(f"::warning::{name}: {error}")
            failed += 1
            continue
        (out / name).write_text(json.dumps(data, separators=(",", ":")))
        print(f"{name}: {len(data)} entries")
    return 1 if failed == len(jobs) else 0


if __name__ == "__main__":
    if len(sys.argv) != 6:
        sys.exit(__doc__)
    sys.exit(main(*sys.argv[1:]))

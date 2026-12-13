"""Generate the offline realm table using the reference CLI's Python environment."""
from importlib.metadata import version
from pathlib import Path
from oci import regions

if version("oci-cli") != "3.98.0" or version("oci") != "2.194.0":
    raise SystemExit("Expected oci-cli 3.98.0 and oci 2.194.0")
rows = []
for alias, region in sorted(regions.REGIONS_SHORT_NAMES.items()):
    realm = regions.REGION_REALMS[region]
    rows.append(f"{alias} {region} {regions.REALMS[realm]}\n")
assert {row.split()[1] for row in rows} == set(regions.REGIONS)
(Path(__file__).resolve().parents[1] / "data/regions.txt").write_text(
    "".join(rows), encoding="utf-8", newline="\n"
)

"""Generate the offline realm table using the reference CLI's Python environment."""
from pathlib import Path

from reference_versions import require_reference_or_exit

# Fail before importing the SDK or writing data/regions.txt when the
# environment does not match reference-versions.json.
require_reference_or_exit()

from oci import regions  # noqa: E402
rows = []
for alias, region in sorted(regions.REGIONS_SHORT_NAMES.items()):
    realm = regions.REGION_REALMS[region]
    rows.append(f"{alias} {region} {regions.REALMS[realm]}\n")
assert {row.split()[1] for row in rows} == set(regions.REGIONS)
(Path(__file__).resolve().parents[1] / "data/regions.txt").write_text(
    "".join(rows), encoding="utf-8", newline="\n"
)

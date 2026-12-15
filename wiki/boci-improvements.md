# Improvements from boci

On 2026-12-15, the user approved bringing six capabilities from boci to roci. The scope covered Object Storage upload, resume, bulk transfers and sync, OCI configuration and key setup, completion and browser bootstrap, seeded differential parity, broader macOS and Windows verification, a public compatibility guide and changelog, and more release channels with a standalone updater.

At the start of that work, `neves/roci@c74d97b` already had Homebrew and mise installation, archive checksums and provenance, Linux offline parity, and startup smoke checks on macOS and Windows. `neves/boci@b31804fe` supplied the reference implementations for the additional capabilities. Oracle OCI CLI 3.98.0 supplied the compatibility reference.

On 2026-12-15, the user chose the `wiki/` directory in the roci repository for this record.

See the [wiki index](index.md).

On 2026-12-15, an interruption required [recovering changes from the implementation worktrees](recovering-worktrees.md).

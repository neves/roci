# Changelog

## Unreleased

- Added Object Storage uploads, including multipart upload and resume, bulk upload and download, bulk deletion of objects and versions, and bidirectional sync.
- Added API signing key and profile setup, shell completion, and browser-based OCI bootstrap.
- Added seeded differential testing and expanded macOS and Windows checks for downloads, session storage, and file permissions.
- Added `roci update` for direct installs, with a check-only mode, checksums and GitHub build provenance verification. Update failures now print a concise `next step:` recovery hint per failure family, and GitHub CLI stderr is no longer echoed into diagnostics.
- Added `roci doctor`, a local extension that explains configuration and authentication setup problems with remediation, without displaying credentials, contacting OCI or writing configuration, with a `--json` mode for automation.
- Added `roci completion <shell>`, a local extension that prints the bash or PowerShell completion definition to stdout without modifying startup files.
- Added `roci search-commands <query...>`, a local extension that searches pinned command paths and help descriptions offline with deterministic ranking.
- Added `roci compatibility <command...>`, a local extension that reports a pinned command's recorded support level from an embedded snapshot, offline.
- Added a Nix flake and AUR binary packaging.
- Added Linux musl builds for x64 and ARM64 and a Scoop distribution channel for Windows x64.
- Published the Oracle OCI CLI compatibility guide with offline parity counts and known differences.

## 0.0.1

- First standalone roci release, based on Oracle OCI CLI 3.98.0.
- Shipped prebuilt Linux (glibc), macOS and Windows binaries through GitHub Releases, with mise and Homebrew installation.

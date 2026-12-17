# Distribution

The [Release workflow](../.github/workflows/release.yml) builds locked release archives for all seven targets. Running it manually on a branch builds and tests the candidate artifacts without publishing. Pushing a tag that matches the Cargo version publishes the checksummed, attested archives, then updates the package channels.

| Channel | Install | Release access |
| --- | --- | --- |
| GitHub Releases | Extract the archive for your architecture and put `roci` (or `roci.exe`) on PATH. | Repository Actions token with release and artifact attestation permissions. |
| mise | `mise use -g github:neves/roci` | Uses GitHub Releases directly. |
| Homebrew | `brew install neves/tap/roci` | `HOMEBREW_TAP_TOKEN` with Contents write access to `neves/homebrew-tap`. |
| Scoop | Add the `neves` bucket as shown in the README and run `scoop install neves/roci`. | `SCOOP_BUCKET_TOKEN` with Contents write access to `neves/scoop-bucket`. |
| Nix | `nix profile install github:neves/roci` | The flake builds from pinned Nix inputs and the Cargo lockfile. Intel macOS uses the Nixpkgs 26.05 Darwin input. Append `/vVERSION` to pin the source release. |
| AUR | `yay -S roci-bin` | An AUR account with ownership of `roci-bin`, its SSH key in `AUR_SSH_PRIVATE_KEY`, and the verified AUR SSH host key in the `AUR_KNOWN_HOSTS` repository variable. |

Scoop and AUR packages and musl download assets become available with the first release published by this workflow.

Before publishing, the Release workflow verifies each staged archive (Linux, macOS, and Windows) on its native runner (architecture, digest, and executable mode are recorded; a non-native host reports the target as unverified instead of passing) as a clean installation with `scripts/verify_clean_install.py`: it extracts into a temporary directory with a fresh home and restricted PATH, checks archive contents and executable permissions, and runs version, nested help, a validation failure, and a signed loopback request with disposable credentials. The same check can be run locally against a staged archive without publishing anything. The same representative portable parity subset (`tests/portable-parity.json`, run by `scripts/portable_parity.py`) executes against every packaged archive on its native runner, with exclusions and their reasons recorded in the manifest; it complements the complete Linux manifest replay and is not full parity. Musl archives additionally run `scripts/alpine-smoke.sh` inside Alpine on the native runner architecture (no emulation), verifying embedded help data, a validation failure, deterministic offline output, and no runtime dependencies beyond musl libc.

Download `SHA256SUMS` alongside a direct-install archive for a checksum check. To verify its build provenance, use the tag you downloaded, for example:

```sh
gh attestation verify roci-linux-x64.tar.gz --repo neves/roci \
  --signer-workflow neves/roci/.github/workflows/release.yml \
  --source-ref refs/tags/v0.0.1 --deny-self-hosted-runners
```

To roll back a direct install, verify the previous release archive and replace the executable with the one from that archive. Use the package manager's version selection for managed installs.

## Draft release notes

Generate a reviewable draft from an explicit revision range (the
previous tag is resolved automatically when `--from` is omitted):

```sh
python3 scripts/release_notes.py --to HEAD --output /tmp/draft.md
```

Items are grouped by subject heuristics, keep their commit hash for
tracing, and ambiguous entries land in a "Needs review" section.
Regenerating preserves text between the manual-notes markers and
refuses to overwrite a file without them, so curated changelog
sections are never replaced automatically. The tool publishes nothing
and creates no tags; move reviewed text into `CHANGELOG.md` manually.

## Update a direct install

Run `roci update --check` to compare the installed version with the latest stable release. Run `roci update` to install it. The updater uses an authenticated GitHub CLI that supports `gh attestation verify`, and `tar` for extraction. It needs write access to the executable's directory.

Before replacing the executable, roci checks the archive's SHA-256, verifies GitHub build provenance for the release workflow and exact tag, and checks the extracted binary's version. It uses the asset for the running binary's architecture and libc. On Windows, the previous executable is retained as `roci.previous.exe`. If an interrupted update leaves `roci.exe` missing, rename `roci.previous.exe` back to `roci.exe`. Use your package manager to update a managed install.

Downloads and verification happen in a `.roci-update-*` staging
directory beside the executable, under an update lock; the installed
binary is replaced by rename only after every check passes, and the
directory is synced after the rename on Unix. Killing an update
mid-download therefore leaves the previous verified binary running
and at most a stale staging directory, which the next update reclaims
under the lock before staging its own download; `--check`, managed,
up-to-date and early-failure paths never reach staging and leave it
for that next install attempt. Failed updates remove
their staging directory. Unix rename replacement is atomic within the
directory; Windows cannot replace a running executable, hence the
`roci.previous.exe` retention above — there is a brief window where
`roci.exe` is absent if the process dies between the two renames, and
renaming the previous file back is the recovery. Managed installs
(Homebrew, Scoop, mise, Nix, system packages) are refused before any
download and remain the package manager's responsibility.

The recovery state machine (executable model and bounded enumeration
in `tests/update.rs`, ticket 95) tracks the installed artifact
separately from staged files. Legal states are the previous or the
new verified binary, each with no stage or one stale stage:

| Event | Installed after | Stage after |
| --- | --- | --- |
| Managed refusal, `--check`, up to date, query/lock/installed-version failure, kill before staging | unchanged | unchanged |
| Download, checksum, SBOM, attestation, extraction, candidate-version, sync or replace failure | unchanged | removed (stale stage reclaimed first) |
| Kill during staging or cleanup | unchanged | stale, reclaimed by the next install attempt |
| Kill after the rename, before cleanup | new verified binary | stale, reclaimed by the next install attempt |
| Success | new verified binary | removed |

Only the last two rows change the installed binary, and both happen
after checksum, SBOM, attestation and candidate-version checks pass;
no transition installs an unverified candidate or downgrades, and
there is no public rollback command. The model covers Unix rename
replacement and sequences of failures/restarts up to its stated
bound. Outside it: the Windows two-rename window above, power-loss
durability beyond the best-effort directory sync, a same-directory
writer swapping files between verification and rename, and trust in
`gh`/`tar` themselves. No atomicity beyond the platform rename
contract is assumed.

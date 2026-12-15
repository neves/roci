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
| npm | `npm install -g roci-cli` | Access to `roci-cli` and the seven `@neves/roci-*` packages. Set a granular write token in `NPM_TOKEN` or authorize `release.yml` as a trusted publisher for each package. |

Scoop, AUR, npm and musl download assets become available when the first release with this workflow is published. The npm launcher requires Node.js 18 or newer. npm installs a native package for the matching OS, architecture and Linux libc with no install script. Keep optional dependencies enabled. npm verifies the staged package bytes when reusing an already-published version.

Download `SHA256SUMS` alongside a direct-install archive for a checksum check. To verify its build provenance, use the tag you downloaded, for example:

```sh
gh attestation verify roci-linux-x64.tar.gz --repo neves/roci \
  --signer-workflow neves/roci/.github/workflows/release.yml \
  --source-ref refs/tags/v0.0.1 --deny-self-hosted-runners
```

To roll back a direct install, verify the previous release archive and replace the executable with the one from that archive. Use the package manager's version selection for managed installs.

## Update a direct install

Run `roci update --check` to compare the installed version with the latest stable release. Run `roci update` to install it. The updater uses an authenticated GitHub CLI that supports `gh attestation verify`, and `tar` for extraction. It needs write access to the executable's directory.

Before replacing the executable, roci checks the archive's SHA-256, verifies GitHub build provenance for the release workflow and exact tag, and checks the extracted binary's version. It uses the asset for the running binary's architecture and libc. On Windows, the previous executable is retained as `roci.previous.exe`. If an interrupted update leaves `roci.exe` missing, rename `roci.previous.exe` back to `roci.exe`. Use your package manager to update a managed install.

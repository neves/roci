#!/bin/sh
set -eu
case "$1 $2" in
  "release view")
    case "$UPDATE_MODE" in
      current) tag=v$UPDATE_CURRENT ;;
      older) tag=v0.0.0 ;;
      bad-tag) tag=nightly ;;
      bad-version) tag=v1.2 ;;
      noncanonical-version) tag=v01.2.3 ;;
      view-fail) echo 'release metadata unavailable' >&2; exit 1 ;;
      already-updated)
        tag=v$UPDATE_NEW
        cp "$UPDATE_FIXTURE/roci" "$UPDATE_INSTALLED.next"
        mv "$UPDATE_INSTALLED.next" "$UPDATE_INSTALLED"
        ;;
      *) tag=v$UPDATE_NEW ;;
    esac
    draft=false
    if [ "$UPDATE_MODE" = draft ]; then draft=true; fi
    printf '{"tagName":"%s","isDraft":%s,"isPrerelease":false}\n' "$tag" "$draft"
    ;;
  "release download")
    [ "$3" = "v$UPDATE_NEW" ]
    dest=$PWD
    case "$UPDATE_MODE" in
      bad-sums) printf 'invalid manifest\n' > "$dest/SHA256SUMS" ;;
      malformed-sums) printf 'invalid\n' > "$dest/SHA256SUMS" ;;
      duplicate-sums) cat "$UPDATE_FIXTURE/SHA256SUMS" "$UPDATE_FIXTURE/SHA256SUMS" > "$dest/SHA256SUMS" ;;
      *) cp "$UPDATE_FIXTURE/SHA256SUMS" "$dest/" ;;
    esac
    if [ "$UPDATE_MODE" != missing-archive ]; then
      cp "$UPDATE_FIXTURE/"*.tar.gz "$dest/"
    fi
    if [ "$UPDATE_MODE" = bad-digest ]; then
      set -- "$dest/"*.tar.gz
      printf 'corrupt' >> "$1"
    fi
    ;;
  "attestation verify")
    case "$*" in
      *"--repo neves/roci --signer-workflow neves/roci/.github/workflows/release.yml --source-ref refs/tags/v$UPDATE_NEW --deny-self-hosted-runners") ;;
      *) exit 1 ;;
    esac
    if [ "$UPDATE_MODE" = wrong-version ] || [ "$UPDATE_MODE" = version-exit ]; then
      tmp=$(mktemp -d)
      if [ "$UPDATE_MODE" = wrong-version ]; then
        printf '#!/bin/sh\necho 0.0.0\n' > "$tmp/roci"
      else
        printf '#!/bin/sh\nexit 4\n' > "$tmp/roci"
      fi
      tar -czf "$3" -C "$tmp" roci
      rm -rf "$tmp"
    fi
    [ "$UPDATE_MODE" != attest-fail ]
    ;;
  *) exit 1 ;;
esac

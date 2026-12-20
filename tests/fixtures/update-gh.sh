#!/bin/sh
set -eu
# Optional invocation log for transition-trace tests (ticket 95).
if [ -n "${UPDATE_LOG:-}" ]; then printf 'gh %s\n' "$*" >> "$UPDATE_LOG"; fi
case "$1 $2" in
  "release view")
    case "$UPDATE_MODE" in
      current) tag=v$UPDATE_CURRENT ;;
      older) tag=v0.0.0 ;;
      bad-tag) tag=nightly ;;
      bad-version) tag=v1.2 ;;
      noncanonical-version) tag=v01.2.3 ;;
      view-fail) echo 'release metadata unavailable' >&2; exit 1 ;;
      view-fail-secret) echo "token $UPDATE_SECRET rejected" >&2; exit 1 ;;
      malformed-json) echo 'not JSON'; exit 0 ;;
      already-updated)
        tag=v$UPDATE_NEW
        cp "$UPDATE_FIXTURE/roci" "$UPDATE_INSTALLED.next"
        mv "$UPDATE_INSTALLED.next" "$UPDATE_INSTALLED"
        ;;
      installed-version-invalid|stage-unavailable)
        tag=v$UPDATE_NEW
        if [ "$UPDATE_MODE" = installed-version-invalid ]; then
          printf '#!/bin/sh\necho invalid\n' > "$UPDATE_INSTALLED.next"
        else
          printf '#!/bin/sh\necho "%s"\nmv -- "${0%%/*}" "${0%%/*}.moved"\n' "$UPDATE_CURRENT" > "$UPDATE_INSTALLED.next"
        fi
        chmod +x "$UPDATE_INSTALLED.next"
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
    if [ "$UPDATE_MODE" = download-fail ]; then exit 1; fi
    if [ "$UPDATE_MODE" = download-blocked ]; then
      touch "$UPDATE_FIXTURE/download-started"
      # The test owns the write end and closes it after killing the updater.
      # Never resume copying into a stage that recovery may already reclaim.
      if IFS= read -r _; then
        echo "unexpected input during interrupted download" >&2
      fi
      exit 1
    fi
    dest=$PWD
    case "$UPDATE_MODE" in
      bad-sums) printf 'invalid manifest\n' > "$dest/SHA256SUMS" ;;
      malformed-sums) printf 'invalid\n' > "$dest/SHA256SUMS" ;;
      missing-sums) ;;
      duplicate-sums) cat "$UPDATE_FIXTURE/SHA256SUMS" "$UPDATE_FIXTURE/SHA256SUMS" > "$dest/SHA256SUMS" ;;
      *) cp "$UPDATE_FIXTURE/SHA256SUMS" "$dest/" ;;
    esac
    if [ "$UPDATE_MODE" = unreadable-archive ]; then
      for asset in "$UPDATE_FIXTURE/"*.tar.gz; do
        mkdir "$dest/${asset##*/}"
      done
    elif [ "$UPDATE_MODE" != missing-archive ]; then
      cp "$UPDATE_FIXTURE/"*.tar.gz "$dest/"
    fi
    if [ "$UPDATE_MODE" != missing-archive ]; then
      cp "$UPDATE_FIXTURE/"*.sbom.json "$dest/" 2>/dev/null || true
    fi
    if [ "$UPDATE_MODE" = sbom-swapped ]; then
      for f in "$dest/"*.sbom.json; do
        sed -i "s/$UPDATE_NEW/9.9.9/" "$f"
      done
    fi
    if [ "$UPDATE_MODE" = bad-digest ]; then
      set -- "$dest/"*.tar.gz
      printf 'corrupt' >> "$1"
    fi
    ;;
  "attestation verify")
    case "$3" in *.tar.gz) ;; *) [ "$UPDATE_MODE" != attest-fail ]; exit $? ;; esac
    case "$*" in
      *"--repo neves/roci --signer-workflow neves/roci/.github/workflows/release.yml --source-ref refs/tags/v$UPDATE_NEW --deny-self-hosted-runners") ;;
      *) exit 1 ;;
    esac
    if [ "$UPDATE_MODE" = extract-fail ]; then
      printf 'invalid archive\n' > "$3"
    fi
    if [ "$UPDATE_MODE" = staged-file-exists ]; then
      touch ./roci
    fi
    if [ "$UPDATE_MODE" = installed-file-disappears ]; then
      mv "$UPDATE_INSTALLED" "$UPDATE_INSTALLED.moved"
    fi
    case "$UPDATE_MODE" in
      wrong-version|version-exit|version-unavailable|version-non-utf8|candidate-disappears|sync-fail|replace-fail)
      tmp=$(mktemp -d)
      case "$UPDATE_MODE" in
        wrong-version) printf '#!/bin/sh\necho 0.0.0\n' > "$tmp/roci" ;;
        version-exit) printf '#!/bin/sh\nexit 4\n' > "$tmp/roci" ;;
        version-unavailable) printf '#!/missing-interpreter\n' > "$tmp/roci" ;;
        version-non-utf8) printf '#!/bin/sh\nprintf "\\377"\n' > "$tmp/roci" ;;
        replace-fail)
          printf '#!/bin/sh\necho "%s"\nmv "$UPDATE_INSTALLED" "$UPDATE_INSTALLED.moved"\nmkdir "$UPDATE_INSTALLED"\n' "$UPDATE_NEW" > "$tmp/roci"
          ;;
        candidate-disappears|sync-fail)
          printf '#!/bin/sh\necho "%s"\nrm "$0"\n' "$UPDATE_NEW" > "$tmp/roci"
          if [ "$UPDATE_MODE" = sync-fail ]; then
            printf 'ln -s /dev/null "$0"\n' >> "$tmp/roci"
          fi
          ;;
      esac
      # Fixture-internal repack, not a roci tool invocation: keep it out of the trace log.
      UPDATE_LOG= tar -czf "$3" -C "$tmp" roci
      rm -rf "$tmp"
      ;;
    esac
    [ "$UPDATE_MODE" != attest-fail ]
    ;;
  *) exit 1 ;;
esac

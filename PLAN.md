# Build roci one feature at a time

Develop an independent Rust CLI compatible with Oracle's OCI CLI. Ship a
standalone executable named `roci`. Keep the CLI independent of Python and
the OCI SDK. Optional development tools may run separately.

**Start with R37az.** Take the first open item, split broad items into smaller
steps before implementation and commit one passing behavior at a time.

## Baseline and rules

- Use `oci-cli==3.98.0` on Python 3.12 as the reference. Capture expected
  behavior in this repository. A golden records stdout, stderr, exit code,
  relevant file changes and normalized requests for a case.
- The initial target is 9,397 leaf commands. Generate a local inventory from
  the pinned reference, classifying direct API mappings as Generated and
  commands with additional logic as Custom. Track shared Engine features
  separately. Reconcile any inventory differences before claiming full parity.
- Use local replay, temporary credentials and isolated HOME directories.
  Never send test operations to a real account. Verify signed requests with
  the temporary public key. Never retry an uncertain mutation through another CLI.
- Keep the CLI's Click-compatible parsing and OCI signing under project
  control. Review new crates for portability and binary size.

## Definition of done

1. Start with a failing case or tooling test. Add missing fixtures locally
   using the pinned CLI against a fake endpoint. Never change expected output
   just to match Rust. Named cases below are targets to create here.
2. Check success and a relevant error. Compare all recorded behavior.
   Distinguish request-only coverage from full response coverage.
3. Require 100% Rust line, function and region coverage with `./scripts/coverage.sh`. Run the [verification commands](README.md#development) and all previously
   passing cases. Fail on unexpected skips and regressions.
4. Record evidence and tick the item. Leave blocked items open with a reproducer.

## 1. Establish independent parity reporting

- [x] **R01** Create a local case runner and golden format. Start with
  `version`, `version-short` and `version-before-help` from
  [the version fixtures](tests/cases/version.json). Require three executed passes
  against `target/release/roci` and a failing check for a wrong version.
- [x] **R02** Add a Rust case manifest and status report. Track passing IDs,
  request-only coverage, fully verified leaves, Engine features and remaining
  cases separately. Derive counts from the current corpus. Report an untested
  leaf if it has no case. Invalidate stale results when fixtures change.
- [x] **R03** Add an offline CI job that builds with Cargo.lock and runs the
  manifest on Linux. Disable fallback, isolate HOME, deny external requests
  and fail if the process tries to use real configuration.
- [x] **R04** Capture size, version startup and signed list latency with
  the [startup benchmark](tests/iam_smoke.rs). Add a first-request timestamp at the fake endpoint.
  Record it separately from process exit and rerun at each phase boundary.

## 2. Finish the first end-to-end command

Keep [iam region list](src/regions.rs) working through each extraction.
Use the [local replay fixtures](tests/support/mod.rs) and their ephemeral key.

- [x] **R05** Register `generated-get-iam-region-list` as request-only.
  Validate method, route, headers, key ID and RSA signature.
- [x] **R06** Add response cases for one region, then an empty list. Pin key
  ordering, missing fields, ignored fields and the trailing newline.
- [x] **R07** Extract profile loading. Test flag, environment and default
  precedence with conflicting values and a missing profile.
- [x] **R08a** Match config and key path expansion, legacy locations and missing config on EOF.
- [x] **R08b** Match POSIX permission warnings and suppression.
- [x] **R09a** Extract signing. Verify PKCS#1 and PKCS#8 signatures.
- [x] **R09b** Support encrypted PKCS#8 and passphrase errors.
- [x] **R09c** Support encrypted legacy PKCS#1 keys.
- [x] **R10** Extract endpoint selection. Verify the signed host and path
  for explicit endpoints and resolve default regions and realms offline.
- [x] **R11a** Match service error output for a recorded 403.
- [x] **R11b** Match malformed list response handling.
- [x] **R12** Add `os ns get` through the same client. Create the
  `os-ns-get` golden to pass with a scalar response and no duplicated signing.
- [x] **R13** Implement connection timeouts using the slow-header fixture.
- [x] **R14a** Pin `--no-retry`, one attempt and timeout errors.
- [x] **R14b** Replay transient failures with capped retries and backoff.

## 3. Replace hard-coded dispatch with the shared command surface

- [x] **R15** Generate a compact service index from a locally extracted spec at
  build time. Prove all 9,397 leaf paths resolve and version output needs
  no service decoding. Keep the release binary self-contained.
- [x] **R16a** Load one service on demand and render leaf help.
- [x] **R16b** Match service and group help behavior.
- [x] **R16c** Render root help.
- [x] **R17** Parse root options with Click ordering. Start with version and
  help precedence, then add short aliases, repeated flags and unknown options.
- [x] **R18a** Parse leaf arguments from spec metadata. Split conversions by
  type and test missing required options, invalid choices and exit code 2.
- [x] **R18b** Validate boolean, floating-point and bounded integer options.
- [x] **R18c** Validate date and time options.
- [x] **R19a** Select RC files and resolve default profiles against environment and flags.
- [x] **R19b** Resolve command aliases, including scoped aliases and conflicts.
- [x] **R19c** Support parameter aliases and profile-specific leaf defaults.
- [x] **R19d** Apply region, endpoint and retry defaults with explicit option precedence. Add output and auth defaults with their respective features.
- [x] **R20** Execute the two existing GETs from operation metadata. Remove
  their hard-coded routes once the same parity cases pass through dispatch.
- [x] **R21a** Encode and sign optional query parameters on namespace GET.
- [x] **R21b** Interpolate validated bucket paths and decode bucket responses.
- [x] **R21c** Map conditional headers and repeated query values.

## 4. Expand by shared Engine feature

For every row below, select one representative invocation first. Run the
affected generated cases together, group failures by cause and add a separate
checkbox per remaining cause. Enable only proven operations. Keep a report of
unsupported spec shapes so new commands cannot be silently skipped.

- [x] **R22** Follow page tokens with `os bucket list --all`. Check request
  order, aggregation, termination and an empty last page.
- [x] **R23** Apply list limits and page size across page boundaries.
- [x] **R24** Match table output using `os-ns-get-output-table`.
- [x] **R25a** Query response envelopes with JMESPath and format raw string results.
- [x] **R25b** Match incomplete expressions, invalid identifiers, unknown functions and argument counts.
- [x] **R25c** Resolve named RC queries after the response arrives.
- [x] **R26** Read JSON arguments from `file://`, then stdin. Test malformed
  input before any request is sent.
- [x] **R27a** Merge JSON option defaults below explicit flags and above RC defaults.
- [x] **R27b** Generate full command JSON templates without credentials.
- [x] **R27c** Render complex parameter examples and unknown option diagnostics.
- [x] **R28a** Serialize POST bodies in SDK order and sign the exact bytes including explicit nulls.
- [x] **R28b** Verify malformed complex input, nested values and non-ASCII wire encoding.
- [x] **R29a** Sign namespace metadata PUT with populated and empty bodies.
- [x] **R29b** Sign zone record PATCH with conditional headers and nested records.
- [x] **R29c** Handle bucket DELETE confirmation, cancellation, force and conditional requests.
- [x] **R30a** Sign object HEAD and GET, stream bytes to stdout and verify checksum header behavior.
- [x] **R30b** Download to a file, replace existing content and clean up after interruptions.
- [x] **R31a** Verify the create and read operations used by a DRG lifecycle waiter.
- [x] **R31b** Follow state transitions, including multiple target states, without repeating the POST.
- [x] **R31c** Replay terminal errors and timeout with no real waits.
- [x] **R32a** Select authentication by flag, environment and RC defaults and reject unsupported modes.
- [x] **R32b** Sign with temporary security token files and handle expired and malformed sessions.
- [x] **R33a** Reuse the in-memory signing identity and transport across requests.
- [x] **R33b** Validate instance certificate identity and fingerprint.
- [x] **R33b2** Sign a local federation request with the instance key.
- [x] **R33c** Test an instance-principal command end to end with fake metadata and federation.
- [x] **R34a** Sign resource principal 2.2 requests with inline or file credentials.
- [x] **R34b** Inventory remaining resource principal protocols and refresh behavior for the Engine audit.
- [x] **R35a** Classify every pinned callback and identify the direct SDK operation,
  HTTP method and response type where available. Report gaps by reason.
- [x] **R35b** Compare the full inventory against the case manifest and operation registry.
  Require a recorded case per enabled command and list all remaining commands.
- [x] **R35c1** Replay the network service object GET cohort from direct bindings.
- [x] **R35c2** Generate independent offline request and response cases across all object GETs.
- [x] **R35c3a** Encode repeated query values using SDK collection formats.
- [x] **R35c3b** Generate required typed arguments for object GETs.
- [x] **R35c3c** Resolve path aliases and nonstandard endpoint templates.
- [x] **R35c3d** Select model variants using response discriminators.
- [x] **R35c3e** Replay direct binary downloads without a preliminary object HEAD.
- [x] **R35c3f** Decode arrays, maps, strings, and empty responses and handle required collection arguments.
- [x] **R35c3g** Replay inventory work request behavior.
- [x] **R35d1** Generate array responses and replay paginated compute and network lists.
- [x] **R35d2** Decode and paginate item collections with wrapper fields.
- [x] **R35d3** Bind the remaining direct GETs including AWR result types and required headers.
- [x] **R35d4** Capture HEAD response metadata and render entity tags.
- [x] **R35e1** Replay direct DELETE requests and verify cancellation before dispatch.
- [x] **R35e2a** Poll deleted resources until a matching state or HTTP 404.
- [x] **R35e2b** Poll work requests and handle missing work-request clients.
- [x] **R35e2c** Capture NoSQL delete results and the remaining delete variants.
- [x] **R35e3a** Bind scalar write fields from generated callbacks and verify signed JSON bodies.
- [x] **R35e3b** Capture complex JSON inputs, constant fields and empty action requests.
- [x] **R35e3c** Capture overwrite prompts, nested bodies and POST downloads.
- [x] **R35e3d** Generalize resource and work request polling to generated writes.
- [x] **R35e3e** Handle composite resource identifiers and incomplete reference getter calls.
- [x] **R35e3f** Verify upload bodies, required request headers and exceptional write shapes.
- [x] **R35e4** Validate confirmation, polling and response variants for generated writes.
- [x] **R35e5** Regenerate repeated request-body options and verify ordered lists.
- [x] **R35f1** Refresh instance and file-backed 2.2 resource principals once on 401.
- [x] **R35f2** Replay 1.1 token exchange using local instance and federation endpoints.
- [x] **R35f3** Replay 2.1, 2.1.1 and 2.1.2 token exchange with environment credentials,
  including version-specific security context and token path handling.
- [x] **R35f4** Replay a 3.0 chain through a leaf principal and parent token exchange.
- [x] **R35f5a** Sign instance delegation headers and test profile token loading.
- [x] **R35f5b** Exercise OKE workload identity against a local TLS token exchange.
- [x] **R35f5c** Validate PKCS#11 authentication with a local software token.
- [x] **R35f6a** Match expired-session confirmation and region selection.
- [x] **R35f6b** Create an ephemeral session key, login URL and loopback callback.
- [x] **R35f6c** Persist renewed credentials in a selected profile and protect existing files.
- [x] **R35f6d** Connect expired-token handling to login and stop before replaying the original request.
- [x] **R35f7** Support the three request ID aliases and persisted propagation.
- [x] **R35f8** Validate explicit and environment CA bundles with a local TLS service.
- [x] **R35f9** Route service requests through an explicit HTTP proxy.
- [x] **R35f10** Match instance principal authentication purpose handling.
- [x] **R35f11** Test realm-specific and dual-stack service host selection.
- [x] **R35f12** Add redacted debug diagnostics and the short debug alias.
- [x] **R35f13** Replay release information and latest-version lookups offline.
- [x] **R35f14** Exercise interactive auto-prompt entry and cancellation.
- [x] **R35f15** Resolve complete and partial environment credentials and federation endpoint overrides.
- [x] **R35f** Reconcile every global flag and alias with data/global-options.txt
  and audit output, validation, configuration and environment precedence.
- [x] **R35g** Apply customer encryption keys to object metadata and download requests.
- [x] **R35** Audit all remaining Engine keys, transport options and generated
  failures. Append one step per gap until every Generated leaf passes its
  applicable cases, including all generated cases.

## 5. Custom commands and robustness

- [x] **R36** Inventory remaining Custom leaves by shared behavior using
  the extracted inventory and recorded cases.
  Emit an ordered queue with affected IDs and counts. Reconcile it with status.
- [x] **R37a** Bind renamed wrapper arguments to generated requests and waiters.
- [x] **R37b** Replay wrappers with unchanged parameter names and recheck captures after normalizing Click warnings.
- [x] **R37c** Resolve wrapper defaults and constants used in bodies and queries.
- [x] **R37d** Resolve keyword forwarding, renamed path parameters and validated ID arguments.
- [x] **R37e** Extract direct SDK operations from custom callbacks with replayable requests.
- [x] **R37f** Assemble nested request objects from flattened wrapper inputs, including secret references.
- [x] **R37g** Replay wrappers that parse and forward JSON, including file input.
- [x] **R37h** Capture text files passed as fields to delegated operations.
- [x] **R37i** Translate nested options and default empty objects on cluster and channel commands.
- [x] **R37j** Translate JSON option objects into individual arguments in delegated operations.
- [x] **R37k** Accept API key text, files and standard input with exclusive source validation.
- [x] **R37l** Map deployment credentials, certificate files and maintenance windows for GoldenGate.
- [x] **R37m** Support Oracle migration connection SSH keys and wallet inputs.
- [x] **R37n** Dispatch Network Firewall operations by application, service and decryption profile type.
- [x] **R37o** Trace shared Rover cluster callbacks and replay their delegated operations.
- [x] **R37p** Capture file output from Rover certificate downloads.
- [x] **R37q** Sign and upload raw Log Analytics files and standard input.
- [x] **R37r** Sign octet-stream uploads and preserve literal filenames for file-only wrappers.
- [x] **R37s** Support upload names derived from files and literal sandbox input.
- [x] **R37t** Validate and encode Terraform state files for import jobs.
- [x] **R37u** Validate generated and supplied Vault secret content.
- [x] **R37v** Bind IAM tag lifecycle actions and group membership requests.
- [x] **R37w** Bind SDK update bodies, backup-copy region routing and enrichment job waiters.
- [x] **R37x** Reproduce the two Cloud Bridge asset source callback errors before transport.
- [x] **R37y** Build Data Guard details for existing and new systems and VM clusters.
- [x] **R37z** Bind inference JSON bodies and streamed prediction responses.
- [x] **R37aa** Map image imports and exports to Object Storage tuples and URIs.
- [x] **R37ab** Build Functions creation source details and validate local archive files.
- [x] **R37ac** Build and validate archive, container, and pre-built Functions updates.
- [x] **R37ad** Handle successful Functions mutations and invalidate matching cached invoke endpoints.
- [x] **R37ae** Replay Object Storage version listings with page limits, prefixes and continuation metadata.
- [x] **R37af** List Object Storage objects with body cursors, prefixes and streaming output.
- [x] **R37ag** Share automatic namespace lookup across namespace-bound Object Storage commands.
- [x] **R37ah** Render Object Storage HEAD metadata and restore status.
- [x] **R37ai** Restore archived Object Storage versions with the requested availability window.
- [x] **R37aj** Bind Object Storage re-encryption requests and customer-key files.
- [x] **R37ak** Copy Object Storage objects with reference defaults, encryption headers and work request polling.
- [x] **R37al** Bind Database backup list scope, expiry filters and version alias.
- [x] **R37am** Resolve Log Analytics group lookup options and signed request paths.
- [x] **R37an** Replay Log Analytics group compartment changes with conditional headers.
- [x] **R37ao** Replay Log Analytics group updates and deletes with reference confirmation behavior.
- [x] **R37ap** Bind Data Flow application and run wrappers with plain text and JSON options.
- [x] **R37aq** Bind OS Management Hub update arrays and work request metadata.
- [x] **R37ar** Replay OS Management Hub analytics filters, metrics and response metadata.
- [x] **R37as** Bind Data Integration weekly schedule fields and option aliases.
- [x] **R37at** Project Data Integration schedule frequency response variants.
- [x] **R37au** Resolve the database home before Database patch and patch-history requests.
- [x] **R37av** List Databases by resolving DB homes, then listing their Databases with reference filters and limits.
- [x] **R37aw** Replay Rover node approval through the shared node update operation.
- [x] **R37ax** Bind Rover node update fields and default lifecycle details.
- [x] **R37ay** Capture Rover node secret prompts through the shared update operation.
- [x] **R37aza** Replay the Rover node add-workload BUCKET variant through the
  shared update operation. Capture the GET/PUT flow, existing-workload ordering,
  filters, and missing/blank bucket and compartment errors.
- [ ] **R37azb** Replay the IMAGE variant, including image validation, export,
  and the shared Rover node update.
- [ ] **R37** Implement the most common missing program operation on one
  representative leaf. Repeat with a new checkbox per operation until no
  shared program gaps remain. Recheck all affected leaves after each change.
- [ ] **R38** Expand remaining hand-written commands into individual checklist
  items. Start with read-only commands, then file transfers, multipart and
  bulk operations, then interactive setup and session flows. Test side effects
  in temporary directories and replay success, cancellation and partial failure.
- [x] **R38a** Implement `profile current` with effective profile selection,
  config inheritance and credential-file status reporting. Covered by
  `profile-current-default` against a temporary config.
- [x] **R38b** Implement `profile list` with inherited profile values,
  credential status, query/raw output, and missing-config handling. Covered
  by three cases in `profile-list.json`.
- [x] **R38c** Implement `profile diagnose` with profile validity,
  credential and region findings, and effective overrides. Covered by healthy,
  missing-profile, and environment-region override cases.
- [x] **R38d** Implement `compute volume-attachment list` with scope validation,
  instance compartment lookup, filters, pagination, and response decoding.
  Covered by compartment, instance, paginated, and validation cases.
- [ ] **R39** Check unsupported command and option errors, including exit
  codes and absence of network or filesystem side effects.
- [x] **R40** Run seeded differential fuzzing of modeled GET commands against the
  pinned CLI on isolated fixtures. Save seeds and promote replayable mismatches
  into [regression cases](tests/fuzz-regressions.json).

## 6. Release gates and rollback

- [ ] **R41** Run the complete corpus without the Rust allowlist. Require
  every applicable case and leaf to pass, account for platform skips, review
  accepted divergences and resolve any new differences. Repeat the existing
  differential fuzz seeds and promote mismatches to cases.
- [ ] **R42** Run parity on Linux, macOS and Windows. Build and smoke-test
  every existing release target, including ARM64 and musl where shipped.
  Verify a clean install runs without the source tree.
- [ ] **R42a** Verify Windows file permission warnings on a Windows runner.
- [ ] **R43** Repeat the [benchmark](README.md) on the same hardware with
  release artifacts. Report binary bytes, first run, median and p95 across
  100 fresh processes with warm OS caches. Check the original targets of
  version startup under 50 ms and first request on the wire under 100 ms.
- [ ] **R44** Prepare a release candidate with checksums and installation
  instructions. Test clean installs and upgrades in temporary directories.
- [ ] **R45** After release approval, publish versioned roci binaries.
  Verify downloaded artifacts and document rollback to a prior build.
- [ ] **R46** Rehearse a reference upgrade. Regenerate the local inventory,
  review changed goldens and verify the previous release remains reproducible.

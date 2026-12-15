# Recovering interrupted implementation work

On 2026-12-15, a workspace credit interruption ended four agents working on the [improvements from boci](boci-improvements.md). Their final messages described only part of the work saved locally. Both commits and uncommitted files were still available in their worktrees.

On 2026-12-15, `neves/roci@f9c5c18` combined the saved changes. The recovery imported commits first, applied tracked diffs with Git's three-way merge, and copied the untracked source and tests separately. Setup, updater, and Object Storage all changed the CLI entry point, so the merge kept each route and verified them together.

On 2026-12-15, the Linux Rust workspace suite passed at `neves/roci@3e11a0e`. The whole-suite build caught an old function name in a session unit test even though the dedicated setup and bootstrap tests passed. This is a reason to run the workspace suite after integrating changes to shared modules.

See the [wiki index](index.md).

On 2026-12-15, a second credit interruption left Object Storage review fixes uncommitted. `neves/roci@9921cbe` incorporated those changes and added loopback regressions for prefix-qualified exclusions and multipart checksums computed from local bytes. The same branch incorporated the staged setup credential changes and a regression for declining key replacement.

On 2026-12-15, the Linux workspace suite passed on `neves/roci@2963863` with 288 tests and one ignored benchmark. The isolated coverage run measured 91.68% of lines, 91.90% of functions and 89.21% of regions. The repository's 100% gate still required additional coverage. The Linux x64 musl archive also ran on Alpine, and the Linux x64 Nix derivation evaluated without building.

On 2026-12-15, `neves/roci@7d004ef` incorporated the three coverage worktrees recovered after a usage-limit interruption. The isolated Linux run passed 391 tests and measured 99.71% lines, 100% functions and 98.76% regions. At that commit the 100% threshold in `scripts/coverage.sh` still failed. The line listing emitted by LLVM showed no wholly unexecuted source lines even though its summary counted 33 uncovered lines. The summary determined the gate result.

The full isolated Linux run at `6cea06b` passed 400 tests with one ignored. After rerunning the three suites changed in `8de74bc` and merging their profiles, the strict report measured 99.83% lines, 100% functions and 99.15% regions. The gate still reported 20 uncovered lines and 116 uncovered regions in setup and Object Storage. The updater reached 100% on all three metrics. Formatting and Clippy passed.

The seven remaining worktrees were checked against the recovery commits before cleanup. At `e602f39`, the fresh isolated Linux run passed 409 tests with one ignored benchmark, and the release parity suite passed all 9,441 recorded cases. Formatting and Clippy passed. The strict coverage gate still reports 20 uncovered lines and 107 uncovered regions, for 99.83% line, 100% function, and 99.22% region coverage. The remaining gaps are in setup and Object Storage.

At `4adf6f2`, Nix evaluation passed for all four declared systems, including Intel macOS with its own Nixpkgs pin. The local Linux x64 npm and AUR installations and the Alpine musl smoke test passed.

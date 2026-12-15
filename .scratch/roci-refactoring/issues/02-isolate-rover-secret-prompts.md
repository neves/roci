# 02: Isolate Rover secret prompts

**What to build:** Give `rover node set-secrets` one command-owned implementation for choosing prompts and preparing input for the signed update.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] With either flag or both flags selected, and when neither is selected, replay the recorded prompt order and update payload.
- [x] Empty input and EOF retain their current output and exit status and stop before sending an update.
- [x] Replay the generated command case and the focused Rover parity cases.

## Answer

`src/rover/set_secrets.rs` owns `rover node set-secrets` preparation:
prompt selection (either flag, both, or neither meaning both), prompt
order, empty-input and EOF diagnostics, and binding each secret into the
update values in place of its flag marker. `main` only prints the returned
diagnostic. Verified with unit tests for every flag combination and
empty/EOF, plus the `rover_node` parity tests replaying prompt order and
update payloads.

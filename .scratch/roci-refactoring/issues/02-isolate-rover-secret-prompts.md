# 02: Isolate Rover secret prompts

**What to build:** Give `rover node set-secrets` one command-owned implementation for choosing prompts and preparing input for the signed update.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] With either flag or both flags selected, and when neither is selected, replay the recorded prompt order and update payload.
- [ ] Empty input and EOF retain their current output and exit status and stop before sending an update.
- [ ] Replay the generated command case and the focused Rover parity cases.

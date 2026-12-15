# 09: Isolate setup key persistence

**What to build:** Give key setup one place to trace staging, locking, publication, and rollback of a key pair while keeping prompts and confirmation with setup.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Existing key pairs are preserved when staging or publication fails partway through.
- [ ] If another process creates a destination during setup, the conflict is reported and that destination is preserved.
- [ ] Verification covers file permissions, overwrite confirmation, and the fingerprint of the published key.

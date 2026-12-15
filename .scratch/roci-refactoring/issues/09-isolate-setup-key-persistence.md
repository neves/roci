# 09: Isolate setup key persistence

**What to build:** Give key setup one place to trace staging, locking, publication, and rollback of a key pair while keeping prompts and confirmation with setup.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] Existing key pairs are preserved when staging or publication fails partway through.
- [x] If another process creates a destination during setup, the conflict is reported and that destination is preserved.
- [x] Verification covers file permissions, overwrite confirmation, and the fingerprint of the published key.

## Answer

`src/setup/key_persistence.rs` owns key-pair persistence: staging both keys
beside their destinations, the per-directory lock with destination
revalidation (a destination created by another process is reported and
preserved), public-then-private publication with no-clobber semantics, and
rollback of the public key (restoring the previous one or removing the new
one, keeping the backup when rollback itself fails). Fingerprint and PEM
material live there too; prompts and overwrite confirmation stay in setup.
Verified with the moved unit tests plus the setup and setup_bootstrap
integration suites (permissions, confirmation, published fingerprint).

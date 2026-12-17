------------------------------- MODULE Sync -------------------------------
(***************************************************************************)
(* Ticket 97: can concurrent Object Storage sync workers reach a          *)
(* deletion step before every required listing and transfer condition      *)
(* holds?  This small model abstracts `SyncDeletionPlan` in                *)
(* crates/object-storage/src/transfer/bulk.rs and its two consumers.       *)
(* It is independent of the Rust property harness (ticket 93) and a        *)
(* model check here does not certify the implementation; see               *)
(* docs/verification.md for the mapping, bounds and limitations.           *)
(*                                                                         *)
(* Action -> implementation event mapping.  The model lets listing,        *)
(* worker completion and extra collection interleave freely, which         *)
(* over-approximates both directions:                                      *)
(*                                                                         *)
(*   ListPage / ListFail                                                   *)
(*     Upload: one page of the remote destination listing in               *)
(*     sync_upload, after all uploads joined; a page error or repeated     *)
(*     cursor returns before plan.finish() is reached.                     *)
(*     Download: one page of the remote source listing in run(); a page    *)
(*     error propagates before delete_extra() is reached.                  *)
(*   Complete / Fail (one pending item)                                    *)
(*     Upload: one parallel_map upload worker outcome (or a failed         *)
(*     sync_conditions HEAD, or a dry-run condition check).                *)
(*     Download: one parallel_map download worker outcome for the          *)
(*     current page (or an inspect/conflict failure, or a dry-run          *)
(*     selection).  Workers are joined before the deletion decision:       *)
(*     parallel_map joins every started thread, and the plan is built      *)
(*     from the final failure count.                                       *)
(*   ConsiderExtra                                                         *)
(*     Upload: consider_remote_extra() for one listed remote object.       *)
(*     Download: consider_local_extra() for one entry of the local         *)
(*     post-order walk in delete_extra().  In the implementation           *)
(*     collection is gated by may_collect_extras() and, for download,      *)
(*     happens only after the listing completes; the model allows it       *)
(*     earlier and even when a transfer already failed, which only adds    *)
(*     interleavings the deletion gate must still reject.                  *)
(*   Finish                                                                *)
(*     SyncDeletionPlan::finish(): Applied releases the collected          *)
(*     extras for deletion, Planned reports them in a dry run, and         *)
(*     Suppressed releases nothing.  Finish is enabled only once no        *)
(*     worker is pending (the join above) and either the listing           *)
(*     completed with every extra considered, or a prerequisite            *)
(*     already failed so collection/listing was skipped                  *)
(*     (may_collect_extras() false) and finish() can only suppress.         *)
(*     A failed listing never reaches Finish: the error propagates.        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Items,            \* selected source entries needing a transfer decision
    Entries,          \* destination entries that could be considered
    Selected,         \* destination entries matching a selected source path
    Filtered,         \* destination entries excluded by --include/--exclude
    Pages,            \* number of listing pages (bounded)
    Delete,           \* --delete given
    Dry,              \* --dry-run given
    FailuresAllowed   \* FALSE only for the successful-trace configuration

ASSUME Selected \subseteq Entries
ASSUME Filtered \subseteq Entries
ASSUME Pages \in Nat /\ Pages >= 1

Extras == Entries \ Selected
Eligible == Extras \ Filtered

VARIABLES
    page,          \* listing pages fetched so far
    listing,       \* "open", "complete" or "failed"
    pending,       \* items whose worker has not reported an outcome
    done,          \* items whose worker succeeded (or was skipped)
    failed,        \* items whose worker failed
    considered,    \* extras offered to the deletion planner
    collected,     \* extras the planner accepted as eligible
    outcome,       \* "none", "suppressed", "planned" or "applied"
    deleted        \* extras actually deleted (never in a dry run)

vars == <<page, listing, pending, done, failed,
          considered, collected, outcome, deleted>>

TypeOK ==
    /\ page \in 0..Pages
    /\ listing \in {"open", "complete", "failed"}
    /\ pending \subseteq Items
    /\ done \subseteq Items
    /\ failed \subseteq Items
    /\ considered \subseteq Extras
    /\ collected \subseteq Eligible
    /\ outcome \in {"none", "suppressed", "planned", "applied"}
    /\ deleted \subseteq Eligible

Init ==
    /\ page = 0
    /\ listing = "open"
    /\ pending = Items
    /\ done = {}
    /\ failed = {}
    /\ considered = {}
    /\ collected = {}
    /\ outcome = "none"
    /\ deleted = {}

\* Fetch the next listing page; fetching the last page is the terminal
\* page (no continuation token), which completes the listing.
ListPage ==
    /\ outcome = "none"
    /\ listing = "open"
    /\ page < Pages
    /\ page' = page + 1
    /\ listing' = IF page + 1 = Pages THEN "complete" ELSE "open"
    /\ UNCHANGED <<pending, done, failed, considered, collected,
                   outcome, deleted>>

\* A page request fails, or the cursor repeats: the error propagates
\* and no deletion decision is ever reached.
ListFail ==
    /\ outcome = "none"
    /\ listing = "open"
    /\ FailuresAllowed
    /\ listing' = "failed"
    /\ UNCHANGED <<page, pending, done, failed, considered, collected,
                   outcome, deleted>>

Complete(i) ==
    /\ outcome = "none"
    /\ i \in pending
    /\ pending' = pending \ {i}
    /\ done' = done \cup {i}
    /\ UNCHANGED <<page, listing, failed, considered, collected,
                   outcome, deleted>>

\* A worker failure may arrive at any point, including after the
\* listing completed and extras were collected (the late failure).
Fail(i) ==
    /\ outcome = "none"
    /\ FailuresAllowed
    /\ i \in pending
    /\ pending' = pending \ {i}
    /\ failed' = failed \cup {i}
    /\ UNCHANGED <<page, listing, done, considered, collected,
                   outcome, deleted>>

\* Offer one destination extra to the planner.  Filtered extras are
\* considered but never collected; selected entries are not extras
\* and are never offered.
ConsiderExtra(e) ==
    /\ outcome = "none"
    /\ e \in Extras \ considered
    /\ considered' = considered \cup {e}
    /\ collected' = IF e \in Filtered THEN collected
                    ELSE collected \cup {e}
    /\ UNCHANGED <<page, listing, pending, done, failed, outcome, deleted>>

\* The deletion decision: SyncDeletionPlan::finish().  Every
\* precondition is explicit so the defect experiment can remove one.
GateHolds ==
    /\ Delete
    /\ failed = {}   \* removed by the --counterexample defect experiment
    /\ listing = "complete"

Finish ==
    /\ outcome = "none"
    /\ pending = {}
    /\ listing # "failed"
    /\ \/ (listing = "complete" /\ considered = Extras)
       \/ ~Delete
       \/ failed # {}
    /\ outcome' = IF ~GateHolds THEN "suppressed"
                  ELSE IF Dry THEN "planned" ELSE "applied"
    /\ deleted' = IF GateHolds /\ ~Dry THEN collected ELSE {}
    /\ UNCHANGED <<page, listing, pending, done, failed,
                   considered, collected>>

\* After a decision, or after a listing failure aborted the sync, the
\* command exits: terminal stuttering, not a deadlock.
Terminated ==
    /\ outcome # "none" \/ listing = "failed"
    /\ UNCHANGED vars

Next ==
    \/ ListPage
    \/ ListFail
    \/ \E i \in Items : Complete(i) \/ Fail(i)
    \/ \E e \in Extras : ConsiderExtra(e)
    \/ Finish
    \/ Terminated

\* Weak fairness on Next: every action strictly progresses a bounded
\* measure (pages fetched, workers reported, extras considered, or the
\* single Finish), so a fair behavior reaches a decision.  Used only
\* by the successful-trace configuration's temporal property.
Spec == Init /\ [][Next]_vars /\ WF_vars(Next)

(***************************************************************************)
(* Safety invariants: no deletion step is reachable unless every           *)
(* required condition held at the decision.                                *)
(***************************************************************************)
NoDeletionWithIncompleteListing ==
    deleted # {} => listing = "complete"

NoDeletionAfterFailure ==
    deleted # {} => failed = {}

NoDeletionOfFilteredOrSelected ==
    deleted \cap (Filtered \cup Selected) = {}

NoDeletionInDryRun ==
    Dry => deleted = {}

NoDeletionWhenDisabled ==
    ~Delete => deleted = {}

\* A dry run plans exactly the collected eligible extras and mutates
\* nothing; an applied decision deletes exactly those extras.
PlannedOnlyInDryRun ==
    outcome = "planned" => Dry /\ deleted = {}

AppliedDeletesCollected ==
    outcome = "applied" => deleted = collected

\* Non-vacuity witness for the trace configuration: negating this
\* invariant makes TLC print a reachable successful deletion trace.
NoDeletionYet == deleted = {}

\* Temporal form of the same witness, checked under fairness in the
\* failure-free configuration: a successful sync eventually deletes.
EventuallyDeleted == <>(deleted # {})

=============================================================================

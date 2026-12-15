# 06: Isolate database listing

**What to build:** Give `db database list` one workflow for finding DB Homes, querying their databases, filtering the results, and applying the overall limit.

**Blocked by:** None (can start immediately).

**Status:** resolved

- [x] Replay covers multiple DB Home pages, empty compartments, and queries across multiple homes.
- [x] Display-name and lifecycle filters, result order, and the overall limit match the recorded behavior.
- [x] Focused database listing tests and full offline parity pass.

## Answer

`src/database/listing.rs` owns the `db database list` workflow as a state
machine: it holds back display-name/lifecycle/sort filters, limit, and page
from the DB Home query, pages through homes, binds filters (display name as
`db_name`) and each `db_home_id` for the per-home queries, and applies the
overall limit across homes in result order. The client only issues the
requests the listing asks for and renders the finished rows. Verified with
unit tests (home paging, filters, empty compartments, cross-home limit) and
the five `database_list` parity tests.

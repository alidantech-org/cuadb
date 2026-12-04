---
{id: TSK-CBAA349E36CE,name: Show exact row counts and PostgreSQL storage on demand,type: task,status: completed,priority: medium,created_at: 2026-12-04T02:14:58.088Z,updated_at: 2026-12-04T02:35:18.555Z,order: 4096,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T02:14:58.604Z},{from: in-progress,to: completed,at: 2026-12-04T02:35:18.555Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-CBAA349E36CE/1796350498607-start,started_at: 2026-12-04T02:14:58.799Z,end_ref: refs/tracking/TSK-CBAA349E36CE/1796351718557-end,ended_at: 2026-12-04T02:35:18.555Z,summary: {files: 19,insertions: 417,deletions: 102}}]}}}
---

# Show exact row counts and PostgreSQL storage on demand

## Goal

Let people see a precise count of rows they can browse and understand what a size figure measures. Keep routine tree expansion and page navigation responsive while providing accurate per-relation statistics when users ask for them.

## Context

PostgreSQL row estimates come from planner statistics and can be stale or absent. Size values for ordinary PostgreSQL relations come from current filesystem measurements and include different storage components. Partitioned parents need a scoped aggregate of their physical child storage. Offer a time-bounded, explicitly requested exact row count for real PostgreSQL and SQLite tables. Continue using clearly labeled estimates while browsing normally. Preserve authorization, read-only connection pools and names validated by the catalog. SQLite per-table storage may remain unavailable when the adapter has no precise accounting.

## Acceptance checklist

- [x] Verify on-demand counts and refresh behavior for PostgreSQL and SQLite.
- [x] Verify exact physical PostgreSQL storage and the scope of partition totals.
- [x] Verify the labels distinguish snapshot counts, estimates and unavailable measurements.

## Comments

### 2026-12-04T02:35:18.243Z · PETER IRUNGU

Verified exact counts for PostgreSQL partitioned tables and SQLite tables, count-route denial with missing application grants, and exact PostgreSQL bytes against pg_total_relation_size on a leaf. Indexes labels the measured storage scope, and Simple keeps the Indexes control accessible. Kept planner estimates on routine browsing and excluded foreign storage from partition totals.

---
{id: TSK-4CF6C0DFDC33,name: "Improve SQL writing, results, and records workflows",type: task,status: completed,priority: medium,created_at: 2026-12-04T03:14:44.562Z,updated_at: 2026-12-04T03:24:29.539Z,order: 3072,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T03:14:44.862Z},{from: in-progress,to: completed,at: 2026-12-04T03:24:29.539Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-4CF6C0DFDC33/1796354084865-start,started_at: 2026-12-04T03:14:44.916Z,end_ref: refs/tracking/TSK-4CF6C0DFDC33/1796354669542-end,ended_at: 2026-12-04T03:24:29.540Z,summary: {files: 10,insertions: 421,deletions: 31}}]}}}
---

# Improve SQL writing, results, and records workflows

## Goal

Help users compose and execute a specific piece of SQL, inspect the result, and work more efficiently with columns and rows in the explorer. Keep the connection target clear and retain existing execution and paging safeguards.

## Context

The server already authorizes, classifies, limits and audits SQL. Reuse that path for selection execution and editor tabs. Keep unsaved drafts in memory and isolate them by database profile so switching targets cannot silently reuse the old query. Improve source formatting and avoid rewriting quoted content. Build on the existing SQL results and inspector instead of replacing working routes. Let users pin a useful column and select ranges in wide, windowed grids. Keep existing exports and view settings intact. Verify behavior with disposable fixtures, and check that switching connections and changing result tabs do not leak retained state between accounts or profiles.

## Acceptance checklist

- [x] Compose multiple drafts and run a selected statement through the authenticated SQL endpoint.
- [x] See readable status and timing for query result output.
- [x] Pin a column and select row ranges in the records grid, retaining bounded paging.

## Comments

### 2026-12-04T03:24:29.193Z · PETER IRUNGU

Chromium verified SQL drafts, execution target and selected-only payload, query summary, pinned columns, keyboard resize, Shift row ranges, and next-row inspection in a 1,000-row windowed grid. The authenticated SQL permission and transaction suite and live catalog/row tests passed on disposable PostgreSQL and SQLite.

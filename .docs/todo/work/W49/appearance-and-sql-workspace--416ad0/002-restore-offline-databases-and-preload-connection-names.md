---
{id: TSK-FAA8B84C6ACC,name: Restore offline databases and preload connection names,type: task,status: completed,priority: medium,created_at: 2026-12-04T03:14:11.809Z,updated_at: 2026-12-04T03:24:29.022Z,order: 2048,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T03:14:19.648Z},{from: in-progress,to: completed,at: 2026-12-04T03:24:29.022Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-FAA8B84C6ACC/1796354059652-start,started_at: 2026-12-04T03:14:19.706Z,end_ref: refs/tracking/TSK-FAA8B84C6ACC/1796354669025-end,ended_at: 2026-12-04T03:24:29.023Z,summary: {files: 10,insertions: 421,deletions: 31}}]}}}
---

# Restore offline databases and preload connection names

## Goal

Open the explorer promptly and remember the last selected profile and database independently of the user's table restore setting. Give users a reliable route back to a temporarily offline database without replacing it with unrelated data.

## Context

The server returns authorized profiles and can reopen a derived PostgreSQL database when it restarts. Previously the initial profile list waited on live probes, and the database picker waited for storage sizes. Render names early, look up status separately, and warm the selected PostgreSQL profile's list after selection. Keep the cache short-lived and contained within the active page. Honor explicit links and preserve the saved target on network or server failures. Keep the normal permission checks for restoration and do not cache target contents or credentials.

## Acceptance checklist

- [x] List names before probes and size queries.
- [x] Preserve offline selections and provide Retry and Switch.
- [x] Verify restored targets and scoped connection fragments on disposable data.

Verify the startup path on both desktop and mobile viewport sizes.

## Comments

### 2026-12-04T03:24:28.665Z · PETER IRUNGU

Verified with disposable PostgreSQL in Chromium: remembered database survives with table restore disabled, a simulated temporary failure retains the target, and Retry restores the authorized catalog. Focused profile and SQLite HTTP tests passed. Names and status are fetched independently and optional sizes follow picker names.

### 2026-12-04T03:26:46.655Z · PETER IRUNGU

A final browser run also restarted the CuaDB process and restored the same PostgreSQL database and Indexes view, then verified missing tables, missing profiles, and blocked storage.

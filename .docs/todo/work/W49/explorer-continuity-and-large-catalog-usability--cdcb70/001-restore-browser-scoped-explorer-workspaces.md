---
{id: TSK-9B74DD468771,name: Restore browser-scoped explorer workspaces,type: task,status: completed,priority: medium,created_at: 2026-12-04T01:43:31.951Z,updated_at: 2026-12-04T02:35:17.008Z,order: 1024,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T01:43:32.198Z},{from: in-progress,to: completed,at: 2026-12-04T02:35:17.008Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-9B74DD468771/1796348612209-start,started_at: 2026-12-04T01:43:32.270Z,end_ref: refs/tracking/TSK-9B74DD468771/1796351717012-end,ended_at: 2026-12-04T02:35:17.009Z,summary: {files: 28,insertions: 1909,deletions: 500}}]}}}
---

# Restore browser-scoped explorer workspaces

## Goal

Make the explorer reopen the last successful workspace when someone returns to CuaDB in the same browser. This removes repeated connection and database selection for PostgreSQL users and keeps the browsing setup steady across reloads, fragment swaps and new sign-ins.

## Context

The current browser preferences remember individual settings, but the last-table record skips derived database profiles and the per-table preference keys overlap between connections. Reuse the existing permission-checked database switch when restoring a derived profile. Keep the compact explorer and protect the existing signed-in and trusted local workflows. Account namespaces come from the authenticated shell. Preserve explicit links and store bounded preference data and catalog identifiers only. Use disposable PostgreSQL and SQLite data for verification and keep browser storage optional.

## Acceptance checklist

- [x] Save and restore the last confirmed database, relation and tab with account-isolated preferences.
- [x] Preserve explicit URL precedence and handle an unavailable database, changed grants and removed tables.
- [x] Verify reconnect, storage fallback, profile-scoped table preferences and reset behavior.

## Comments

### 2026-12-04T01:51:57.222Z · PETER IRUNGU

Chromium against a disposable PostgreSQL database verified selecting a second database, reopening its Indexes tab after loading the root URL, restoring the open schema and retaining the 500-row preference. An explicit base-profile URL took precedence. The final acceptance pass will also cover server restart, storage failures and principal changes.

### 2026-12-04T02:35:16.709Z · PETER IRUNGU

Verified in Chromium: a derived PostgreSQL database and Indexes tab reopen across server restart, explicit profile URLs win, missing tables/profiles fall back to the explorer, and blocked localStorage leaves browsing usable. Verified table-specific density, wrapping and reset, plus separate signed-in scopes with the HTTP auth suite. Old unscoped settings are not associated with a new signed-in account.

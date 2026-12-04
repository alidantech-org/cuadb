---
{id: TSK-FAA8B84C6ACC,name: Restore offline databases and preload connection names,type: task,status: in-progress,priority: medium,created_at: 2026-12-04T03:14:11.809Z,updated_at: 2026-12-04T03:14:19.648Z,order: 2048,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T03:14:19.648Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-FAA8B84C6ACC/1796354059652-start,started_at: 2026-12-04T03:14:19.706Z}]}}}
---

# Restore offline databases and preload connection names

## Goal

Open the explorer promptly and remember the last selected profile and database independently of the user's table restore setting. Give users a reliable route back to a temporarily offline database without replacing it with unrelated data.

## Context

The server returns authorized profiles and can reopen a derived PostgreSQL database when it restarts. Previously the initial profile list waited on live probes, and the database picker waited for storage sizes. Render names early, look up status separately, and warm the selected PostgreSQL profile's list after selection. Keep the cache short-lived and contained within the active page. Honor explicit links and preserve the saved target on network or server failures. Keep the normal permission checks for restoration and do not cache target contents or credentials.

## Acceptance checklist

- [ ] List names before probes and size queries.
- [ ] Preserve offline selections and provide Retry and Switch.
- [ ] Verify restored targets and scoped connection fragments on disposable data.

Verify the startup path on both desktop and mobile viewport sizes.

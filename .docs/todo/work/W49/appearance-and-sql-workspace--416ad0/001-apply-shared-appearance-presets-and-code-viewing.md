---
{id: TSK-99E1285D2F13,name: Apply shared appearance presets and code viewing,type: task,status: in-progress,priority: medium,created_at: 2026-12-04T03:10:46.821Z,updated_at: 2026-12-04T03:10:47.062Z,order: 1024,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T03:10:47.062Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-99E1285D2F13/1796353847066-start,started_at: 2026-12-04T03:10:47.127Z}]}}}
---

# Apply shared appearance presets and code viewing

## Goal

Give people a polished CuaDB workspace that adapts to their display preferences. Provide a stronger optional glass appearance, consistent scrollbars, and clearer read-only source for PostgreSQL routines. Keep the compact explorer and the current responsive layout where they already work well.

## Context

CuaDB already supports browser-scoped style settings, palette and icon choices, a compact grid, and a simple metadata definition page. Build on its preference model and theme tokens. Keep all controls usable with keyboard and touch and retain system defaults when preferences are unavailable. Apply glass at panel level so wide tables stay readable and scrolling can still use the existing row window. Add code inspection without exposing a new execution path or editing the saved definition. The current authorization checks and standalone server architecture apply.

## Acceptance checklist

- [ ] Select and customize shared appearance presets across the workspace.
- [ ] Show routine definitions with syntax color and a copy action for original text.
- [ ] Verify styling, scrollbars, and routine viewing alongside focused quality checks.

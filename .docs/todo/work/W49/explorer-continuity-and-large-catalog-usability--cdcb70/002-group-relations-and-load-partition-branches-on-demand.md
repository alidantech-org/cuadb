---
{id: TSK-E4B9D807E44F,name: Group relations and load partition branches on demand,type: task,status: completed,priority: medium,created_at: 2026-12-04T01:52:12.109Z,updated_at: 2026-12-04T02:35:17.661Z,order: 2048,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T01:52:13.786Z},{from: in-progress,to: completed,at: 2026-12-04T02:35:17.661Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-E4B9D807E44F/1796349133793-start,started_at: 2026-12-04T01:52:14.013Z,end_ref: refs/tracking/TSK-E4B9D807E44F/1796351717663-end,ended_at: 2026-12-04T02:35:17.661Z,summary: {files: 26,insertions: 1591,deletions: 357}}]}}}
---

# Group relations and load partition branches on demand

## Goal

Help people distinguish schemas, tables, views and PostgreSQL partitions at a glance. Keep each partition under its accessible parent and let users expand only the portions of a partition hierarchy they need. Keep the existing compact sidebar, flat mode and name search so a large catalog remains navigable.

## Context

PostgreSQL already exposes relation kinds and partition links for Structure. The explorer should build its tree using permission-scoped metadata, support children in another schema, and allow browsing a child when its parent is unavailable. Fetch direct children with a bounded catalog request, apply normal application grants, and preserve repeatable pagination and search. Treat SQLite tables and views with the same grouping and verify their routes without PostgreSQL-only queries. Keep loading, empty and retry states in the sidebar and reuse existing relation links and controls.

## Acceptance checklist

- [x] Group the default tree into Tables and Views, including materialized-view labels.
- [x] Verify direct, cross-schema, restricted and nested branches, pagination and search.
- [x] Verify ordinary SQLite navigation and browser behavior on desktop and mobile.

## Comments

### 2026-12-04T01:58:36.327Z · PETER IRUNGU

Chromium with disposable PostgreSQL confirmed separate Tables and Views, cross-schema branches, nested branches, partition search and table opening. A live HTTP regression test covers the grouped root and direct child query. Final checks will also cover denied parents, pagination and SQLite.

### 2026-12-04T02:35:17.217Z · PETER IRUNGU

Owner follow-up supersedes the Tables disclosure in item 1: tables are direct children of the schema. The compact guide indents by 11px per depth including its border. A divider appears above nonempty metadata and view groups. Simple mode includes Overview and metadata, with conspicuous empty groups omitted. Type-based monochrome icons are default; table-name icons are an opt-in. Chromium at 1440x900, 1280x800 and 390x844 verified nesting, metadata and available view groups. PostgreSQL least-privilege fixture retained a granted child when its parent was denied, and a forced one-item page verified partition pagination. SQLite live tests cover ordinary tables and views.

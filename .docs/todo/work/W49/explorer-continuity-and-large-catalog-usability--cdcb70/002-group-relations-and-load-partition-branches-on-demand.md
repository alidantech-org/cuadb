---
{id: TSK-E4B9D807E44F,name: Group relations and load partition branches on demand,type: task,status: in-progress,priority: medium,created_at: 2026-12-04T01:52:12.109Z,updated_at: 2026-12-04T01:52:13.786Z,order: 2048,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T01:52:13.786Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-E4B9D807E44F/1796349133793-start,started_at: 2026-12-04T01:52:14.013Z}]}}}
---

# Group relations and load partition branches on demand

## Goal

Help people distinguish schemas, tables, views and PostgreSQL partitions at a glance. Keep each partition under its accessible parent and let users expand only the portions of a partition hierarchy they need. Keep the existing compact sidebar, flat mode and name search so a large catalog remains navigable.

## Context

PostgreSQL already exposes relation kinds and partition links for Structure. The explorer should build its tree using permission-scoped metadata, support children in another schema, and allow browsing a child when its parent is unavailable. Fetch direct children with a bounded catalog request, apply normal application grants, and preserve repeatable pagination and search. Treat SQLite tables and views with the same grouping and verify their routes without PostgreSQL-only queries. Keep loading, empty and retry states in the sidebar and reuse existing relation links and controls.

## Acceptance checklist

- [x] Group the default tree into Tables and Views, including materialized-view labels.
- [ ] Verify direct, cross-schema, restricted and nested branches, pagination and search.
- [ ] Verify ordinary SQLite navigation and browser behavior on desktop and mobile.

## Comments

### 2026-12-04T01:58:36.327Z · PETER IRUNGU

Chromium with disposable PostgreSQL confirmed separate Tables and Views, cross-schema branches, nested branches, partition search and table opening. A live HTTP regression test covers the grouped root and direct child query. Final checks will also cover denied parents, pagination and SQLite.

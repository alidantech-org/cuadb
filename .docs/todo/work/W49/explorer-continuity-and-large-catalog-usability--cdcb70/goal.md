---
{id: GOAL-GRP-42E779CDCB70,name: Explorer continuity and large-catalog usability goal,type: documentation,extra: {created_at: 2026-12-04T01:43:19.977Z,group: GRP-42E779CDCB70}}
---

# Explorer continuity and large-catalog usability

Make the existing explorer dependable across browser visits and predictable for users with large databases. The sidebar should explain where a relation belongs and make partitioned PostgreSQL tables easier to navigate. The records grid should retain the current page sizes while preserving its toolbar, scrolling, and inspector on narrow and wide screens.

Acceptance requires real catalog data, graceful restore when a saved object becomes unavailable, browser-isolated preferences, and focused performance evidence for wide grids at 100, 500 and 1,000 rows. The canonical compact shell remains the design reference. Preserve current authorization, read-only browsing and explicit controls for any existing authenticated editing features.

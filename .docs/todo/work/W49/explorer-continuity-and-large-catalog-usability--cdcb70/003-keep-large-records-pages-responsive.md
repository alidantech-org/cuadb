---
{id: TSK-70A79D611D92,name: Keep large records pages responsive,type: task,status: completed,priority: medium,created_at: 2026-12-04T01:58:36.962Z,updated_at: 2026-12-04T02:35:18.093Z,order: 3072,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T01:58:37.206Z},{from: in-progress,to: completed,at: 2026-12-04T02:35:18.093Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-70A79D611D92/1796349517217-start,started_at: 2026-12-04T01:58:37.276Z,end_ref: refs/tracking/TSK-70A79D611D92/1796351718095-end,ended_at: 2026-12-04T02:35:18.094Z,summary: {files: 26,insertions: 1263,deletions: 385}}]}}}
---

# Keep large records pages responsive

## Goal

Keep the records toolbar, scrollbars, column headers and footer usable on desktop and mobile, even at the existing 500 and 1,000 row page sizes. Preserve whole-page selection, copy, filtering and inspector actions while limiting how many rows the browser must lay out at any moment.

## Context

The current full-page HTML grid enters table layout before JavaScript measures every column and repeatedly decorates the rows. A disposable wide fixture confirms document-level overflow and slow rendering across desktop and mobile. Keep the canonical shell and the existing bounded server paging and export contracts. Mount a scrolling window from the delivered page, derive widths before layout and retain semantics for keyboard and row-inspector operations. Keep the standard HTML table at smaller sizes and verify rendering before and after using the same viewport, fixture and browser.

## Acceptance checklist

- [x] Contain overflow and keep sticky headers, toolbar, inspector and footer usable.
- [x] Verify 500 and 1,000 row pages with selection, CSV copy, row inspection and keyboard movement.
- [x] Record matched browser timing and mounted row counts, and verify PostgreSQL and SQLite routes.

## Comments

### 2026-12-04T02:35:17.798Z · PETER IRUNGU

Compared the demo and real shell at 1440x900, 1280x800 and 390x844 in light and dark. Deliberate departures: accessible Data/Structure/Indexes tabs in Simple mode, wrapping toolbar, horizontal scrollbar space and buffered grid for large pages. On a disposable PostgreSQL fixture with 24 columns, Chromium 100/500/1000 rows: desktop baseline readiness 527/1683/3348ms vs 663/912/1470ms, mobile 608/1786/3306ms vs 482/899/1136ms. Mounted counts moved from 100/500/1000 to 100/42/42 desktop and 100/37/37 mobile. At 1,000, a synthetic 12-jump far-scroll sequence was slower (322 to 971ms desktop, 276 to 718ms mobile). No document overflow in either viewport. Verified keyboard focus, inspector, all-page CSV copy, page selection, rapid pagination and raw fragment URL recovery, plus live PostgreSQL row routes and SQLite tests.

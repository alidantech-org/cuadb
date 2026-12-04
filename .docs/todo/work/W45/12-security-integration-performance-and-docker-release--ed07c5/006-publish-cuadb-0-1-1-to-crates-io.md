---
{id: TSK-04A5C77889C4,name: Publish CuaDB 0.1.1 to crates.io,type: task,status: completed,priority: medium,created_at: 2026-12-04T03:51:18.049Z,updated_at: 2026-12-04T03:55:32.808Z,order: 6144,extra: {status_history: [{from: planned,to: in-progress,at: 2026-12-04T03:51:25.320Z},{from: in-progress,to: completed,at: 2026-12-04T03:55:32.808Z}],tracking: {segments: [{base_ref: refs/tracking/TSK-04A5C77889C4/1796356285332-start,started_at: 2026-12-04T03:51:25.401Z,end_ref: refs/tracking/TSK-04A5C77889C4/1796356532819-end,ended_at: 2026-12-04T03:55:32.808Z,summary: {files: 3,insertions: 17,deletions: 4}}]}}}
---

# Publish CuaDB 0.1.1 to crates.io

## Goal
Publish the approved explorer and workspace changes as CuaDB 0.1.1 through the existing crates.io listing. Preserve the already published 0.1.0 release and provide a reproducible source commit on main that matches the verified package. Users should be able to install the new version using Cargo after the registry index refreshes.

## Context
The 0.1.0 package was already published and Cargo rejects another upload under that version. The 0.1.1 package needs the new manifest and lockfile version, bundled frontend assets, and a changelog entry. The existing tag workflow requires its other release jobs to pass before crates.io publishing and still references a retired macOS runner. Use the authorized local Cargo route from a clean source snapshot. The working tree contains separate PostgreSQL connection changes that must stay out of the release. Update the yanked lockfile dependency without a broad dependency refresh.

## Acceptance checklist
- [x] Commit the version, lockfile and changelog on main and push the release source.
- [x] Build the assets and complete Cargo's locked dry run from a clean release snapshot.
- [x] Publish the checked 0.1.1 package and verify the new version in the registry.

## Comments

### 2026-12-04T03:55:32.653Z · PETER IRUNGU

Release commit cae778a is on origin/main. Built assets and verified the locked package with a Cargo dry run and bun run check from an archive matching the release commit. Parallel tests hit an existing shared test-data encryption key race, and the repository test suite passed with RUST_TEST_THREADS=1. Cargo uploaded cuadb 0.1.1 and cargo info downloaded and verified the published registry version. Separate local PostgreSQL TLS changes were excluded.

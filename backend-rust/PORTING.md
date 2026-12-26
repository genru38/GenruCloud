# AwanKu — Rust backend migration candidate

This is a staged migration, **not a production rollout**. The React/Vite/TypeScript
frontend is unchanged; the new backend uses Axum, Tokio and the existing
`storage_data/db.json` + `vault/<userId>` layout. No Gemini integration is added
or changed by this migration. Node remains available as a rollback path.

## Run on a disposable storage root first

From the repository root, install stable Rust and the existing frontend dependencies.
```sh
npm ci
npm run build
cargo build --manifest-path backend-rust/Cargo.toml
cargo test --manifest-path backend-rust/Cargo.toml
cargo clippy --manifest-path backend-rust/Cargo.toml --all-targets
STORAGE_ROOT=./rust-test-storage npm run start:rust
```
The Rust server listens on 127.0.0.1:3000 and serves dist/ by default.
Set AWANKU_BIND=0.0.0.0:3000 only behind an appropriately configured private
network/reverse proxy. AWANKU_DIST and STORAGE_ROOT are optional paths.
For actual migration, stop the Node backend, back up the entire storage root,
test a copy, and only then start Rust against the original root. Do not run the
two servers on the same root concurrently. The Rust file lock protects against
another Rust instance, not the legacy Node server.

## API mapping

| Existing Express API | Rust implementation |
|---|---|
| auth/register, login, me, logout, profile, password | Store authentication and dispatch |
| workspace, storage/sync | Store workspace, sync |
| folders create/rename/move/trash/restore/delete | Store folder operations |
| files upload/note/rename/duplicate/move/content/star/trash/restore/delete | Store file operations |
| GET files/:id/content | Authenticated streamed response |
| trash/empty | Store dispatch |
| frontend static assets and SPA fallback | tower-http ServeDir |

## Compatibility and deliberate differences

- Existing Node scrypt passwords retain the same N=16384, r=8, p=1, output 64 bytes,
  UTF-8 salt; existing session tokens and camelCase record fields are preserved.
- Demo is opt-in and session revocation, email conflict checks, and password rotation
  are preserved. A fresh demo gets a starter folder, not all of the old sample data.
- New IDs use full UUIDs. Existing IDs are untouched.
- Corrupt DB JSON refuses startup instead of creating an empty database.
- Uploads spool to temporary files, enforcing 50 MB/file and 20 files/request;
  downloads stream without loading the full file into RAM.
- Symlinks, traversal components and .trash as an ordinary folder are rejected.
  Filesystem conflicts are refused rather than overwritten. Untracked files are never
  recursively deleted with a folder. Disk changes and JSON writes are not a single
  transaction: a crash or disk error can still leave partial changes; backups are required.
- Same-host file preview is restricted with CSP sandbox/nosniff. Browser preview
  behavior and range requests still need dedicated tests.
- Legacy error details, ordering, demo sample fixtures and some unusual file names
  may differ. The backend retains the old JSON data model rather than introducing SQL.
- Cargo.lock needs to be generated and committed from a real Rust toolchain before
  deployment. Do not enable Rust on production until the full suite, including
  migration/rollback on a backup copy, passes.

## Verification

- Existing Node unit suite: 17 passed.
- Shared HTTP contract against Node (new disposable storage): passed.
- Rust tests: provided, including Node-compatible scrypt vector, isolation and
  corrupt metadata recovery. Not executed locally: cargo/rustc are unavailable.
- CI: workflow tests Rust compilation, Rust tests, Clippy, old Node-format
  database/password/session and file compatibility, and HTTP contract.

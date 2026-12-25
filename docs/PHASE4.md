# Phase 4 — Copy verification and failure handling

## Copy to…

The saved CRC32 option defaults to off, including for older settings. When enabled, the worker hashes each source stream while writing the same chunks to one or two temporary files. After syncing all files in a photo bundle, it reopens every staged destination and checks both length and CRC32 before the first no-replace rename. Readback reuses the 1 MiB copy buffer. Source throughput counts source bytes once.

Each destination costs one additional read. The filesystem may serve reads from cache. CRC32 checks agreement with the bytes read from the card. It cannot establish the integrity of the original or guarantee future storage reliability.

Cancellation is checked between chunks and before commit. Cancellation, a mismatch or a read error during verification drops the current temporary files. Earlier bundles remain committed. Once publication starts, the existing no-replace commit and reverse rollback handle rename errors. A multi-file commit is not crash-atomic.

## Scope and tests

- The UI groups browsing, decode and task state in App. Copy errors distinguish cancellation with progress, unsupported operations, I/O errors and a mismatch with its destination path.
- Core tests use path lists, collision probes and in-memory readers to exercise RAW pairing, XMP write targets, a backup-only naming conflict, known CRC32 values, empty input and read failures.
- The platform archive test uses a temporary RAW, JPEG and XMP bundle. It changes the last byte of the staged RAW in each destination separately, cancels during backup readback, checks cleanup, then verifies the successful copies and byte counts.
- The UI test renders the copy sheet and checks the saved verification preference. No new runtime dependency was added.

Run with `cargo test --workspace --locked -- --test-threads=1`. Camera-specific ignored tests and physical media failure scenarios require separate validation.

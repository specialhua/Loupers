# Phase 3 — Burst review

The Bursts command opens a full-screen overview. Group numbers follow the scan graph and remain stable across edits and filtering. Changing the threshold regroups the existing graph. If the focused photo becomes a singleton, the closest remaining frame in scan order determines the new group. Ties favor the earlier group.

## Review decisions

- A readable, non-rejected keep takes precedence over ratings. Rating ties follow graph order, starting with the seed. Thumbnail failures fall back to another readable frame. Fully rejected groups retain their cards.
- A keep, rejection, positive rating or color label counts as reviewed. Starred and fully rejected are additional filters. Session keeps last while the folder membership stays unchanged. No metadata is written to choose a cover.
- The frame number and group number accept direct input. Brackets navigate matching groups, page arrows move by four frames, and K applies across all pages. Automatic advance defaults to off. With persistent rejects enabled, the XMP worker must finish successfully before advancing. Cancellation and partial saves leave the user on the group.
- The overview requests thumbnails for visible cards, one adjacent row on each side and up to three scrub frames. The existing scheduler prunes obsolete queued requests and the grid texture cache retains its 16 MiB limit.
- The footer saves Auto or 1–5 columns separately from the preview strip. In 1–3 columns, cards wider than 256 physical pixels can request one 1024 px preview after 100 ms on the same frame. Existing screen previews take priority. This uses the bounded preview cache and never requests FullRes.

## Verification on macOS arm64

Run `cargo test --locked -p loupers-ui review::` to exercise the review workflow.

| Test | Coverage |
|---|---|
| thousand_groups_keyboard_scrub_keep_and_regroup | A synthetic graph with 6,000 photo entries sharing a temporary JPEG. Type group 901, scrub to frame 6, navigate by keyboard, preview, compare, keep on page two, verify cover, rejection flags, focus and exact scroll offset, then change thresholds. Checks thumbnail-only scheduling at the jump and during scrubbing, fewer than 40 pending requests at the jump in a 1040 × 760 viewport, and the texture budget. |
| column_controls_resize_cards_and_refine_only_the_hovered_frame | Click each column button, check card dimensions and selection, wait for the hovered preview, verify that FullRes stays idle, and round-trip the settings. |
| wheel_scrolls_over_cards_without_moving_focus | Scroll over cards on both sides of the overview with line and pixel wheel events. Check that the viewport moves, focus stays put and only thumbnails are requested. |
| direct_number_entry_and_double_click | Enter group and frame numbers, double-click a card, raise the threshold to remove every group, then restore results. |
| covers_filters_and_advance | Seed, rating, failed thumbnail and explicit keep precedence, progress filters, successful advance and focus across group merges and splits. |
| persisted_keep_waits_for_success_and_reports_partial_failure | Simulate a missing JPEG in a temporary directory. Verify partial saves, retry the remaining write, advance only on success and replay file change notifications. |

These are headless egui interaction tests. The 1,000-group scenario measures UI behavior with a constructed graph. Real-card scan throughput, GPU frame timing and process RSS were outside this run.

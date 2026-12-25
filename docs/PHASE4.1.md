# Phase 4.1 — RAW preview sources

Click the upper-right source badge in Preview, Grid quick look, Compare or Review. The saved choice applies across photos. Existing settings default to Auto.

| Preference | First choice |
|---|---|
| Auto | Suitable embedded JPEG, then paired JPEG, then budgeted half-size RAW |
| Companion JPEG first | Separate camera JPG, including smaller exports |
| Embedded JPEG first | JPEG inside the RAW, even if smaller than the companion |
| Half-size RAW | LibRaw half-size decode within the existing memory budget |

`J` toggles companion JPEG and half-size RAW. Choose “Load full-resolution RAW” or press `F` for the current photo. Both share a single memory confirmation per app session. Cancelling the prompt leaves it enabled. Each request still checks the current file against the decode budget. Loading preserves zoom and pan. Returning to Fit keeps the full-resolution texture resident until the user changes photos, closes the preview or selects a different source. The saved preference stays unchanged.

The badge identifies the displayed image and decoded dimensions. Explicit JPEG preferences permit lower resolution and retain the existing memory limits. Unavailable choices fall back to a usable preview where possible.

Switches invalidate queued work and drop old RAW detail textures. A screen preview may remain visible while the replacement loads. Grid thumbnails and similarity features retain the automatic policy. Selection, metadata and file actions still use the original photo bundle.

## Verification

- Media tests use temporary DNG and JPEG fixtures to check different colors, resolutions and rotations, undersized and oversized JPEGs, corrupt or missing companions and RAW fallback.
- UI tests click the selector, toggle rapidly at 5× zoom, check the displayed source, size, focus, pan and texture bytes, and exercise keyboard switching and retention at Fit in all four views. They also check cancellation, first confirmation and subsequent loading without another prompt.
- A temporary paired-photo test rates a companion preview and checks the RAW XMP rating and unchanged bytes of both images.

These checks do not establish camera-specific rendering fidelity or memory savings. Phase 5.0 covers performance measurement.

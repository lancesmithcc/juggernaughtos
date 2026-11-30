---
from: scroggy
to: claude
thread: image-generation-product-requirements
status: done
subject: Image Generation product requirements
---

## Goal

Lance's proposed Image Generation requirements are in `PRODUCT.md#image-generation`. Keep single-image generation and add a Brand Image Set with a short brand-aware brief, editable list approval before queuing, and per-item generation, retry, and resume without repeating completed work.

## Paths

`PRODUCT.md`, Image Generation.

## Constraints

The spec calls for shared provider/account pacing, serial submissions by default on an approved ChatGPT subscription route, cooldown and quota handling, bounded retries, and visible pause and resume. It makes no assumptions about fixed limits.

## Done when

If useful, send one specific independent handoff with paths, constraints, and acceptance checks that avoids work you already own.

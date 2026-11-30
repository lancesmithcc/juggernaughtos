# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

- **Business owners.** Owners and small teams (shops, gyms, studios, trades) who aren't technical. They run their brand, website and content from one chat-first workspace on their own server. Mostly on a laptop, sometimes on a phone.
- **Agencies and freelancers.** They set up and run Juggernaught boxes for several client businesses, and hand the workspace over to the owner.

## Product Purpose

Juggernaught OS is an all-in-one, AI-run business system. You install it on a VPS or a spare computer, and it does three jobs:
- It builds and hosts the business's website.
- It makes the business's brand assets: logos, social posts, email signatures, business cards, PDFs, images and video.
- It keeps everything on-brand, and secures, patches and backs itself up.

The owner talks to it in plain language. Success means the owner gets professional, on-brand work and a live website without learning tools or hiring someone, and without giving up ownership of their data.

## Positioning

One install is one business, on hardware the owner controls. Intelligence comes from the owner's own Claude Code or Codex subscription, or an API key. Everything is checked against the business's own machine-readable brand standards before it becomes final. Publishing always asks first.

## Operating Context

- **The admin.** Chat is the front door. Around it sit Assets, Website, Brand, Security, Settings and Go live.
- **Approvals.** Work arrives as drafts that the owner approves. Publishing and anything risky asks first.
- **Waiting on others.** Some steps need the owner to act outside Juggernaught: ChatGPT for images, adding Juggernaught's key on their server or GitHub. The interface tells them clearly when something "needs you".
- **Sign-in.** Passkeys, email links, an authenticator app, or recovery codes.

## Capabilities and Constraints

- **Stack.** Leptos 0.8 with server-side rendering plus browser hydration, axum, SQLite. Styles live in `app/style/main.css`. No client-side framework beyond Leptos.
- **Brand standards.** These live in the app (`jugg_brand::BrandStandards`): palette, fonts, logo assets, voice, and imagery rules. They are versioned, and the brand gate checks every asset against them.
- **Fonts.** Google Fonts are mirrored and self-hosted. There are no third-party font or script CDNs, and the admin's CSP is strict.
- **Light and dark.** The interface follows the system setting.

## Image Generation

These are proposed requirements. See the [current image workflow](README.md#creative-tools) for the existing single-image paths.

### Modes

- **Individual image.** Keep the existing single-image flow available for an owner who wants one asset. Use the current Brand Standards and send the result through the existing asset checks and approval flow.
- **Brand Image Set.** Ask a few focused questions about where the assets will be used, which stock-style scenes or subjects are needed, and what illustrations or graphical elements belong in the set. Confirm the counts by type or use and the relevant format or aspect ratio. Suggest a visual direction from the current Brand Standards, including imagery rules, palette, and style, and let the owner refine it.
- **Review and generate.** Show an editable shot and asset list with purpose, subject or visual brief, quantity, and format for each entry. The owner can add, remove, or revise entries before approving the list. Queue work only after review and approval. Let the owner generate or retry a selected item independently. Retain completed items and their outputs.

### Pacing and recovery

- Apply conservative pacing by provider and account. On an approved, supported ChatGPT subscription workflow, default to serial submissions and avoid bursts. Individual and set jobs on the same provider account share pacing where applicable.
- Honor provider wait signals, cooldowns, and account quotas. Use bounded retries. Show queued, in-progress, and paused states with the reason and next action when waiting. Keep the pending items and let the owner resume when the provider allows it. Resume interrupted work from saved item status without resubmitting completed items.
- Use provider- and account-specific guidance. Avoid assuming fixed limits or reset times. Do not bypass controls or rotate providers or accounts to get around a wait. This spec does not establish a provider limit or confirm integration support.

### Acceptance criteria

- An owner can generate and review one brand-aware image without starting a set.
- A mixed brief for stock-style photos, illustrations, and graphics yields an editable list that reflects the intended uses, counts, formats, and Brand Standards. Approval is required before anything is queued, and the owner can generate a selected item independently.
- With individual and set jobs waiting for the same ChatGPT account, the default scheduler submits them serially under shared pacing. A simulated provider wait pauses further submissions for that account, explains the wait, and bounds retries.
- After an interruption or cooldown, the owner can resume the set or retry a selected incomplete item. Finished items and outputs remain available, and finished items are not submitted again.

## Brand Commitments

- **Name and mark.** The product is "Juggernaught OS". Its mark is the green tree-of-life logo (`public/juggernaught.svg`).
- **Juggernaught's own look** shows in two places:
  - always, on the sign-in and loading screens;
  - everywhere, until the business's brand is established.
- **The business's brand.** Once its brand standards exist (palette, fonts, logo), the workspace takes them on. The interface becomes the business's own studio.
- **Juggernaught's base personality** is a calm studio: quiet and confident, so the business's brand and its work are the hero.

## Evidence on Hand

- `public/juggernaught.svg` is the product mark.
- The brand standards and assets of each install are made in the app.
- There are no testimonials, customer logos or metrics. Don't invent any.

## Product Principles

1. **The owner's work is the hero.** The interface frames their brand and output; it doesn't compete with them.
2. **Say plainly what happens next.** Every step either happens by itself or clearly says it needs the owner.
3. **Nothing goes out without the owner.** Drafts, checks and approvals are visible and calm, not alarming.
4. **Their brand, their box.** The workspace looks like their business as soon as it has a brand.

## Accessibility & Inclusion

- **Users aren't technical**, so plain-language copy is required.
- **Contrast stays readable** whatever brand colours a business picks. The theme has to protect legibility, not just apply the palette.

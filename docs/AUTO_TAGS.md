# Owner-only Auto tags

## Suggested-derived Auto tags (owner decision 2026-12-06, sjfz.33)

For a gallery using the optional frozen Florence Suggested tier, Auto is now a
promotion of that tier, not a competing visual classifier. Existing User tags
remain ordinary authored metadata. An unreviewed Florence label is **Suggested**
unless its own explicit review history qualifies it; after qualification other
current occurrences of the same label become **Auto**, not User tags. There is
no target number of chips. No label starts promoted by virtue of old model scores,
public annotations, the backfill, or the presence of an unrelated User tag.

From a Suggested or promoted Auto chip, accept or reject the label, or open its
grid review button to review more occurrences. The Concept review reports the
number of distinct accepted/rejected photos, the observed reviewed precision,
and the promotion state and reason. The gate uses at least **10 distinct
explicitly reviewed photos** (the existing five-plus-five support total, without
requiring manufactured negatives) and **at least 85% accepted** (the existing
owner precision floor). Skip, uncertainty, frozen evaluation judgments, generic
Concept-builder labels, and ordinary User-tag edits are not new Suggested
decisions. Counts are reviewed-history point estimates, not independent holdout
precision or a probability for an individual photo. Near-duplicates, selection
bias and distribution changes can make that estimate optimistic.

Accept writes the User tag as before (potentially visible on published photos)
and records source-qualified positive evidence. Reject writes an ordinary durable
per-photo Rejection and records negative evidence. Only a current emitted label
on a current, enabled photo can start such evidence. Aliases resolve to the same
Concept, repeated actions count once, and a veto overrides a tag/prediction.
Removing an accepted User tag records a correction (negative); **Undo rejection**
clears the veto and its vote, not a positive. To undo an accidental acceptance
without keeping a negative judgment, remove the tag and then undo the rejection.
The existing Concept learning path still receives authored tags and Rejections;
its separate embedding scores do not authorize promotion. Earlier versions did
not record which feedback actually reviewed a Florence label, so existing tags
and vetoes are preserved but not retroactively scored as those reviews.

A label falls back to Suggested if its reviewed precision/support drops. In
Concept review, **Keep this label Suggested** pauses promotion across the library;
**Allow promotion again** re-evaluates the same gate, without writing or deleting
User tags, votes or vetoes. Known regressions are non-overridable holds: Insect
and Bird remain Suggested. They can still be explicitly accepted as User tags.
The current frozen worker re-emitted Insect on one of the historical spider
negatives and lost one previously correct Bird on the frozen multi-animal set.
See the public-regression proof below. No mutually exclusive animal rule is used.

Storage is additive: `suggestion_feedback_v1` records the canonical Concept and
photo, original allowed label, frozen model/mapping version, thumbnail version
and explicit verdict in the same immediate transaction as the User tag or
Rejection. `suggestion_promotion_off_v1` holds explicit owner pauses. The V6
record schema and existing rejection and opt-out tables are unchanged. The gate
cross-checks current authored records and canonical vetoes on restart; deleted
photos, stale thumbnail/model versions, or undone/missing authorship do not supply
support. Ordinary modern removal/Undo updates the provenance atomically. The
existing `suggestions.redb` results and queue are untouched. Cached Auto rows
carry the new source/policy identity; live metadata, search/facets and review
project directly from current Suggestions and current evidence, so an old cache
cannot resurrect a demoted or vetoed label. Auto provenance requires the actual
label, not a mere implied ancestor. User and remaining Suggested search retain
their hierarchy semantics; matching aliases and opt-outs continue to suppress
automatic results. A configured/previously initialized Suggested gallery with
missing results abstains, never falling back to the legacy scorer. Installations
that have never enabled the optional Suggested worker retain their legacy mode.

Only owner routes expose evidence and promotion state; writable owners can
change it. No new worker, prompt, mapping, network request, photo transfer or
embedding generation is needed. Recalculation refreshes the derived projection
and existing Concept examples from the caches. Existing frozen acceptance rounds
and judgments are unchanged; an older model/policy garden baseline cannot be
used for a new-policy after capture. New rounds have the Suggested source and
promotion policy identities. On image rollback use the retained compatible
gallery/config and the existing **read-only rollback** guard for feedback; do
not use an old writer to Undo new decisions. New readers recheck provenance
against the authored state, and old readers ignore the additive tables. No data
restoration or volume removal is part of ordinary rollback.

### Frozen public regression replay (local, not owner quality)

The retained networkless/read-only/log-none worker image
`sha256:aea77d942429b2d16ff70e5f3dd89fdeb644ddcf6565cc9123d185326fb24064`
processed the same five known negative JPEGs and twenty verified public pairs
from .32/.34. Original file hashes were verified before inference: manifest
`1e85e225b6cc1ccad9a8f471516540f7423460098642cd2152c41ae88db3a8cd`,
mapped output `8344d9f3dd41923569fb81dfa8e1f7c93b3eda41cded5cbb565e1ddf7f1b151b`.
The old spider error persists in Suggested; the original single dog and cat
portraits no longer emit wrong Bird/Dog, and both Dog and Bird remain on the
original pigeon pair. Across the 20 pairs (40 verified targets), the raw source
finds 26 vs the previous engine's 24, but loses one of the baseline-correct
Bird detections (Dog 11/19 vs 10/19, Cat 13/15 vs 12/15, Bird 2/6 vs 2/6 with
one lost). Thus both Insect and Bird remain held, regardless of future counts;
the old quality defects are not declared fixed. The tracked public replay
`gallery-backend/tests/fixtures/suggestion-promotion-regressions.json` exercises
these vetoes through the Rust projection even under simulated perfect feedback.
These already-observed cases are regression vetoes only, not promotion votes,
a fresh holdout, or an estimate of the owner's precision. The owner declined a
new 100-photo manual round; no personal-photo data or judgments were gathered.
This is local implementation evidence, not a production release or host timing.

The sections below describe the historical standalone Auto scoring behavior
and its evidence; they are not the promotion authority for a Suggested gallery.

## Integrated rollout candidate (.13)

The release combines the completed feature chain through Concept review
(`f7235cfe`) with the evidence-bound Flower quarantine (`c8247af7`). The latter
keeps Flower named but inactive and preserves the reviewed calibration evidence;
it does not adjust thresholds against the independent cat fixture. Storage,
owner feedback, personal Concepts, tag search/facets, semantic search and Similar
photos are integrated in the same source tree.

Combined local validation: 324 backend tests passed (4 opt-in tests ignored),
343 frontend tests passed, and typecheck, lint, production build, Rust formatting
and Clippy passed (existing warnings only). All 12 calibration-tool tests passed.
The actual previously pinned gallery executable from manifest
`sha256:1032dfee0469b6129f31eda6bb8cc63640e55b1bacd8ba97c0e18c50c2511d22`
also opened the new authored database, served confirmed User tags and preserved
Rejections in the explicit rollback-reader test. That test was run with
`UROCISSA_PREVIOUS_BINARY`, rather than relying on its no-binary early return.

Exact-image pair verification and host acceptance belong to the infrastructure
rollout. These local checks are not a production backup, N100 benchmark, live
backfill or the owner's 100-photo quality review. The expensive hybrid-scroll
gate was not requested and was not run.

When the optional tagger is configured, photos receive Auto tags from the reviewed,
calibrated built-in Concept vocabulary. User tags remain authored, filled chips;
Auto tags are separate outlined sparkle chips with keyboard/hover confidence
tooltips. Videos are not auto-tagged. Uncalibrated Concepts never fire from their
prompt; they start matching once the owner tags five photos with them (below).

The upload dialog's **Auto-tag** switch starts on and remembers its choice in local
storage. **Publish immediately** still resets off whenever the dialog reopens.
Drop/paste intake uses the same remembered default. Each queued upload snapshots
both choices. Owner requests can set
`/upload?autotag=false`; omission means on. Share uploads cannot set this option.
Duplicate uploads preserve the existing photo's preference.

The photo and selection menus can turn Auto tags on/off. Mixed selections ignore
videos and reject albums. Owner read-only mode disables these changes. Turning
tags off hides them immediately, but does not disable embeddings for semantic
search or Similar photos. Turning them back on uses cached vectors, including
while the sidecar is offline.

Each Auto chip has **Confirm** (check) and **Reject** (cross) buttons. Confirmation
writes the Concept's English name into the ordinary V6 User tags. That tag is
visible to visitors on published photos and remains when tagging is disabled or
the gallery binary is rolled back. Rejection permanently suppresses that stable
Concept ID on the photo, across recomputes, vocabulary releases and model changes.
Removing a matching User tag records the same permanent Rejection, including
while tagging is off or offline. Manually adding a User tag remains possible;
it never erases a Rejection or permits the Concept to auto-apply again.

The selection menu's **Confirm or reject Auto tags** dialog applies a chosen
Concept to every selected photo, including ones without a current prediction.
It previews the exact photo count and how many are published before confirmation.
Videos are ignored and albums are rejected. The dialog states that rejection is
permanent. All decisions require writable owner access and use the existing
snapshot generation checks. Loading, read-only and failed requests keep the
controls and feedback explicit.

## Storage and response boundaries

- Main database: `auto_tags_off_v1` stores authored, default-on preferences. It is
  additive; `auto_tag_rejections_v1` stores permanent `(photo, Concept ID)` decisions.
  The V6 schema stays frozen: confirmations use its existing User tag field.
  Rejections and matching tag removals commit atomically with immediate durability,
  preserving pending edits. Both authored tables belong in normal database backups.
- Disposable `db/embeddings.redb`: `concept_vectors_v1` caches text vectors and
  scoring metadata by exact model ID + vocabulary release. `auto_tags_v1` stores
  predictions, confidence, displayed/hidden placement, thumbnail version, and
  model/vocabulary provenance. `concept_learning_v1` stores derived example sets and
  classifier coefficients under that same model/vocabulary key. Deleting this file
  does not delete preferences, User tags or Rejections.
- The worker validates vectors and preserves the catalog's calibrated activation
  gate. A vocabulary release rematerializes from existing photo embeddings; only
  its Concept prompts need text inference. User tag aliases and per-photo tag
  changes rematerialize from cached vectors too.
- Reconciliation remembers missing vectors. Each embedding write invalidates only
  its photo, avoiding repeated vector reads for the entire pending backfill.
- Owner image records alone include `autoTags`, `autoTagsEnabled`, and
  `autoTagsPending`. Every prediction contains `concept`, `label`, `confidence`,
  and `displayed`; only displayed predictions become chips. Anonymous and share
  records omit all three fields. They are not in the public metadata allow-list.
- `GET /get/auto-tags/<hash>` requires owner authentication. The metadata row
  checks asynchronously while pending (bounded to two minutes per mount).
  `PUT /put/edit_auto_tags` requires writable owner access and accepts either
  `{hash, enabled}` or `{timestamp, selection, enabled}`. Selection validation uses
  the existing snapshot identity/generation checks and publication lock order.
- `PUT /put/auto_tag_decision` accepts `{hash, concept, action}` or
  `{timestamp, selection, concept, action}`, with `action: "confirm" | "reject"`.
  It returns `{photos, label}` using the canonical English name. The owner-only
  `POST /post/auto_tag_selection` previews `{photos, publicPhotos, concepts}` for
  the same target. Decisions synchronously rematerialize from cached vectors;
  no inference is requested, even when the sidecar is offline. Materialization
  and authored writes share the persistence lock so an old worker snapshot cannot
  undo a completed decision. Owner reads also suppress stale rejected/confirmed
  predictions if derived storage is temporarily unavailable.

Owner tag search/facets combine User and Auto tags with provenance and parent
expansion; see `SEARCH.md`. The Concept review view remains a follow-up slice.
Calibration fix `infra-urocissa-autotag-sjfz.16` replaces the positive-enriched
sampling and observed-precision-only gate. Vocabulary `2026-11-08.2` uses
balanced verified classes plus observed and equal-prior precision gates.
Cloud and Snow fail calibration and remain inactive; independent cat/stork and
neutral-image regressions pass. See `CONCEPT_VOCABULARY.md`. The separate live
owner quality review is still required; this source fix authorizes no rollout.
No tagging failure blocks uploads or the photo embedding queue. Derived read
errors show a pending owner state without breaking gallery reads.

## Learning progress and recalculation (.18)

Settings → Photo indexing and the Concept review toolbar show whether Auto tags
are current, recalculating or awaiting an update, the last successful completion
time and the number of displayed suggestions added/removed. An unchanged result
is explicit. Automatic feedback-driven updates and manual recalculation use the
same status. Completion metadata is disposable and starts unknown after restart;
failed runs keep the previous successful time and result.

Every owner tag facet now opens Concept review, including personal Concepts with
no Auto matches. Review shows current positive/negative example counts and the
actual fitted learning method: built-in visual detection, example similarity,
learned classification, inactive or pending. An inactive personal or uncalibrated
built-in Concept with fewer than five positive examples explains how many more
tagged photos are needed. Example similarity uses every Rejection at once, so its
negative count has no gate. For calibrated built-ins, five positive and five explicit
negative examples permit classification, without promising new matches or better
accuracy. These are example/processing counts, not measured precision.

`GET /get/auto-tag-status` is owner-only. Writable owners can invoke
`PUT /put/recalculate_auto_tags` to retrain and recalculate eligible indexed
photos using cached vectors, with no image/text inference or re-embedding.
Rejections, User tags, publication settings and Auto-tags-off preferences remain
authored state. Overlapping manual requests return 409; a failed run can be
retried. New feedback/embeddings invalidate the current-status claim, so an older
snapshot cannot mark newer edits as processed. Guests and share visitors cannot
read the status or run recalculation; read-only owners can inspect status only.

This source feature does not change the independent rollout acceptance in `.13`.

### Feedback memory regression (.23)

Materialization reads and scores at most 256 cached photo vectors per batch.
This avoids interleaving thousands of single-photo matrix scratch allocations
with database reads, which retained large fragmented heaps on production worker
threads. Authored feedback and the single derived-results commit are unchanged.

The ordinary suite compares batched and individual predictions across multiple
chunks, including stale/missing embeddings, rejections and disabled photos.
Run the separate 6,500-photo/30-decision RSS regression alone in the optimized
Linux production runtime (the limit includes the whole process):

```sh
cargo test --locked --profile dev-release repeated_feedback_memory -- --ignored --nocapture
```

## Local acceptance (2026-11-08)

### Personal Concepts and learning (.7)

Every User tag that aliases no built-in Concept defines a personal Concept. Its
stable ID is `personal:` plus the BLAKE3 hash of the trimmed, Unicode-lowercased
name. Case/whitespace variants share a Concept; the display label is an authored
User tag. Album/video tags do not count as photo examples. The existing owner
confirmation/rejection controls and search/facets also accept these Concepts.

At least five distinct tagged photos with current, valid embeddings are required
before a personal Concept can auto-apply. An uncalibrated built-in Concept
(`threshold: null`, such as sunset or beach) learns from the owner's User tags that
name it in the same way (`infra-urocissa-autotag-sjfz.20`): it never fires
zero-shot, so without this it could never show a suggestion the owner could reject.
Calibrated built-ins keep their prompt and threshold; owner positives alone do not
replace them.

Both match by the owner's own examples (`infra-urocissa-autotag-sjfz.22`). Let
`nearest(x)` be a photo's highest cosine similarity to any positive example. A photo
matches when all three hold:

1. `nearest(x)` is at least the cutoff. The cutoff starts at the 10% quantile of each
   example's leave-one-out `nearest` similarity: as close to one example as nine in
   ten examples are to another;
2. the cutoff is raised to the `nearest` similarity of every rejected photo, so a
   suggestion must be closer to the examples than anything the owner rejected;
3. `nearest(x)` exceeds the photo's highest similarity to any rejected photo.

Confidence is `sigmoid(50 * min(nearest - cutoff, nearest - nearest rejection))`, so
0.5 is the boundary and review's least-confident-first order puts borderline matches
first. Every Rejection tightens matching immediately, with no five-negative gate.
Nearest-example matching also finds a Concept whose examples form separate clusters,
which an averaged prototype misses.

The rule replaced a fixed 0.8 cosine cutoff to the examples' normalized mean. With
SigLIP2, unrelated photos are routinely 0.7–0.8 similar, so that cutoff matched
1,074 photos for 19 sunset examples (owner: "most false"), 1,659 for building and
only 28 for person. A diagnostic over the 6,372-photo beesslc library on 2026-11-12
compared rules with held-out examples and Rejections. Only aggregate scores left the
host, and the temporary database copies were deleted:

| Concept (positives/Rejections) | 0.8 to mean | This rule | Held-out positives kept | Held-out Rejections re-suggested |
|---|---|---|---|---|
| sunset (43/13) | 1,074* | 20 | 34/43 | 0/13 |
| building (28/6) | 1,659 | 125 | 6/28 | 1/6 |
| snow (6/2) | 461 | 22 | 6/6 | 0/2 |
| person (20/0) | 28 | 215 | 19/20 | – |

\*Measured at 19/9 examples. A visually broad Concept such as building stays weak:
its examples resemble much of the library, so matching depends on Rejections. A
Concept with diverse examples and no Rejections can still over-suggest until the
first Rejections arrive. These are measured starting rules, not calibrated
probabilities.

With at least five positive and five explicit negative examples, a calibrated
built-in uses an L2-regularized, class-balanced logistic classifier over the
embedding and its calibrated prompt probability. Training and prediction use the
same prior. Positive examples are authored User tags (including confirmations and
built-in aliases); negatives are permanent Rejections, including tag removal.
Unlabelled photos never count as negatives. A conflicting Rejection wins. The
learned confidence cutoff is 0.8. Below the training gate, calibrated built-ins keep
their scoring and activation rules. Opting a photo out of Auto tags does not discard
its authored training examples.

Each feedback batch retrains from cached embeddings and rematerializes the whole
library without inference. Completing/changing an example's embedding also
retrains; ordinary unlabelled backfill only invalidates the completed photo.
Examples are sorted by photo ID, and fitting starts from zero with fixed
iterations. Coefficients are disposable: restarts retrain from current authored
state, never reuse potentially stale saved weights. Rebuilding embeddings and
the derived file with the same model/vocabulary and feedback reproduces the same
predictions. Removing a personal User tag commits its stable Rejection immediately,
even when the tagger is offline.

Local optimized verification: 323 backend tests pass (four opt-in tests ignored),
including training gates, duplicate/alias counting, deterministic rebuilds, a
two-cluster Concept, and real owner HTTP feedback in
public/private gallery modes. A single explicit synthetic benchmark measured
retraining plus full materialization of 7,100 photos, 768 dimensions and 72 built-in
Concepts plus one personal Concept at 282 ms. This is a local measurement, not a
beesslc benchmark. The later owner quality review and rollout gates still apply.
No frontend source changed; the hybrid-scroll gate was not requested or run.

### Original Auto-tag acceptance

Only disposable local data and public/synthetic fixtures were used. With the
pinned CPU sidecar (two threads), a genuinely new default-on PNG had materialized
tags 381 ms after upload/thumbnail completion (inventory verified 8 → 9). An off
upload still reached 7/7 embedded photos. With the sidecar container stopped,
re-enabling that photo returned ready predictions at the first read (1 ms),
proving no new image/text inference was needed. These are focused smoke checks,
not production-host benchmarks or throughput promises.

Automated coverage includes cached Concept reuse, vocabulary invalidation,
per-photo and library aliases, authored preference survival after derived-file
loss, HTTP owner/share/anonymous boundaries, default/off/duplicate upload choices,
selection controls, queue snapshots, and separate outlined chips. Production
rollout and the expensive hybrid-scroll gate remain opt-in.

Frontend checks: 318 tests, type check, lint and production build pass. Backend:
314 tests pass, 3 intentionally ignored; fmt and clippy pass with existing
unrelated warnings only. Vuetify 4.1.5 APIs guided the implementation: no custom
CSS or forced themes. Rendered upload dialog, chips/tooltips and photo menu were
checked in desktop light/dark, narrow 390px desktop, and 390px touch/mobile
light/dark. Dialog/menu surfaces switch colors with the live global theme;
tooltips inherit its theme. Auto-tag survives a page reload while publication
resets. Anonymous photo UI has no Auto tags or owner controls.

The previous deployed-reader candidate `3.4.2-audience-f95f452` also booted against
a disposable copy written by this slice: it opened the V6 typed records table,
read all 7 then-existing media records, and launched Rocket successfully. The
new authored preference table is additive and old readers ignore it.

## Authored feedback acceptance (.6)

The integrated `.6`/`.9` branch passes 319 backend tests (three intentionally
ignored), 332 frontend tests, fmt, clippy (baseline warnings only), TypeScript,
ESLint and the production build. No dependency or custom CSS was added.

HTTP coverage verifies owner-only single/bulk decisions, read-only refusal,
snapshot validation, ordinary User tags visible to visitors, permanent
removal feedback, and stale derived search/facet suppression while preparation
is unavailable. Rejections survive restart, vocabulary/model changes and derived
file deletion. Slow text preparation does not block decision rematerialization.

A fresh offline build of pre-feature `production/reconciled` at `f95f452f` boots
against the authored database, serves the confirmed `chat` User tag anonymously,
omits Auto fields, and leaves the Rejection table intact. Reproduce that extra
binary test by supplying the old executable explicitly:

```sh
UROCISSA_PREVIOUS_BINARY=/absolute/path/to/previous/urocissa \
  cargo test --offline --locked --profile dev-release previous_binary_serves
```

With local synthetic 768-dimensional cached embeddings, each 500-photo HTTP
confirmation/rejection plus synchronous rematerialization completed in 23–26 ms
in `dev-release`, and under 1.34 s in the unoptimized debug build. Both public-
gallery modes were exercised, with no image or text inference. These measurements
are local acceptance checks, not host benchmarks.

Focused component/browser checks covered both chip actions, bulk count and
publication text, keyboard selection, light/dark and live overlay theme changes,
390px width without horizontal overflow, and loading/read-only/error states.
Temporary preview services were stopped. The hybrid-scroll gate was not requested
and was not run. No production backup, deployment, backfill or host benchmark
was performed.

## Concept review acceptance (.8)

Owners can open **Review across the library** from an Auto chip or a tag facet
with Auto matches. The existing gallery displays that Concept's current Auto-tagged
photos, including Trash, least confident first (photo ID breaks confidence ties).
The view excludes disabled photos, stale model/vocabulary/thumbnail predictions,
deleted photos, videos, confirmations and permanent Rejections. It reads cached
predictions only: no new storage, image/text inference or learning behavior.

`POST /get/prefetch?review_concept=<Concept ID or label>` accepts a null body and
returns the ordinary gallery snapshot plus `conceptReview`: canonical `concept`,
`label`, `positiveExamples` and `negativeExamples`. Other filters, semantic
selections and non-default sorts are refused. Anonymous/share requests are denied
before Concept lookup. Example counts use current valid embeddings, count each
photo once, include authored examples on opted-out photos, and let Rejections win
over conflicting User tags. The toolbar shows progress toward the five-positive gate
and, for calibrated built-ins, the five-negative classifier gate; reaching the count is not a quality/rollout approval.

Bulk confirm/reject uses the existing feedback endpoints and compact selection
descriptors. The confirmation preview pins the Concept, selection and snapshot;
a changed snapshot requires a new selection. Successful feedback updates owner
photo-chip caches and refreshes the review/facets without a page reload. Read-only
mode permits inspection but not decisions. Errors retain the selection for retry.

Verification: 324 backend tests pass (four opt-in tests ignored), including real
owner/anonymous/share HTTP tests in public/private gallery modes, confidence
ordering, current-embedding counts, personal Concepts and offline stale-row
suppression after feedback. All 343 frontend tests, type check, lint and production
build pass; fmt and clippy pass with existing unrelated warnings only.

Focused Playwright checks used the real frontend/gallery with a synthetic local
HTTP fixture: both bulk actions refreshed to empty without reload, failed writes
retried safely, and loading/listing-error/empty/read-only states worked. Desktop
light/dark, live overlay theme changes, 390px desktop and touch-mobile layouts,
and long Concept labels were checked without horizontal overflow. This also found
and fixed `infra-ap2l`: gallery tile buttons now support Enter/Space, including
Shift range selection and the desktop hover selector. A tab-order regression
failed before the fix and passes after it.

Vuetify 4.1.5 components/utilities supply the new view and theme-aware dialog; no
custom CSS or dependency was added. Temporary local services were stopped. The
hybrid-scroll gate was not explicitly requested and was not run. No production
backup, deployment, backfill or host benchmark was performed.

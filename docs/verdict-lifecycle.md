# Design: verdict retraction, expiry, and content binding

Status: proposal, not implemented. Today a stored person or model atom contains a
`dcterms:identifier` with a BLAKE3 digest, but the parser does not validate it. The judge
also deliberately lets a previous digest's verdict answer as `stale`. Retraction and expiry
are not represented. This proposal changes those semantics; existing behavior remains in
force until an implementation and migration land.

## Fields and identity

A recorded verdict is an immutable event with a unique event IRI, question, producer and
creation time. It has these three fields:

* `retracts`: optional IRI of one earlier verdict event. A retraction is itself an event,
  has no class label, and names exactly the event it negates. It must have the same question,
  producer authority and content digest as its target. Only that authority may retract it;
  a reader cannot retract the shared corridor's verdict. Reject missing targets, cycles,
  retractions of retractions, and cross-authority or cross-question references. A replacement
  label is a separate event. Event identity and ordering must be durable, not a mutable
  current-person path or an untrusted timestamp; an atomic per-authority append/sequence
  resolves concurrent writes. Retraction is permanent and does not expire.
* `expires`: optional UTC instant on a labeled verdict. It answers strictly before the
  instant; at or after it, it does not answer. Absence means no expiry. Compare instants,
  not strings, and reject malformed values. A clock failure must fail the read rather than
  silently treat an expiry as valid. Capture one instant per evaluation so all candidates
  share the same boundary.
* `content_digest`: required algorithm-tagged digest of the exact bytes judged, currently
  `b3:<lowercase hex>`. Verify it against the supplied content on writes and against the
  requested digest on reads. It binds a verdict to bytes, not an item IRI or a classifier
  version. A changed item cannot inherit an old verdict even if its IRI is unchanged.

The digest already written in legacy atoms can be migrated as `content_digest` only after
validating it against the atom's path and available content. Legacy atoms have no retraction
and no expiry. Malformed or mismatched atoms must be rejected or quarantined, never silently
made eligible. Preserve old event IRIs and provenance during migration. The existing mutable
person atom and write-once model name cannot represent all events; a versioned event store
and an authority-scoped index are required before exposing retraction. Roll out readers and
migration before writers; do not interpret an absent new index as proof of no retraction
until migration is complete.

## Decision and visibility

For the requested question and content digest, load the relevant events and their
retractions. A labeled event is eligible only if its digest matches, it is not retracted,
and it has not expired. Preserve ineligible events in `why` with their reason, but exclude
them from decisions and disagreements. For each person corridor and model classifier,
select the latest eligible labeled event in the authority's durable order; retracting or
expiring a newer event can reveal an earlier eligible one. A retraction itself never answers.
An unparsed model event still has no label and cannot answer.

Rank eligible candidates as today: caller's person corridor, shared person corridor, mapping,
current model then previous models, confident bayes, and finally `pending`. A retracted or
expired person therefore falls through to the next person or producer; a retracted or expired
model falls through to the next model or bayes. Mapping and bayes are computed for the
current content and are not recorded events subject to these fields. Corrections resolve
disagreements only while an eligible person verdict decides. Remove stale verdicts from the
decision order: old-digest events may be shown as history, clearly marked, but never answer
or count as disagreements. An edited item can still receive a current mapping or bayes
answer; otherwise it is pending. Re-judging must account for existing model reservation and
idempotency rules so expiry or retraction cannot accidentally authorize a second paid call.

## Dependencies and invalidation

* **Retraction:** the decision depends on both the verdict and the authority-scoped event
  index that discovers later retractions. Appending a retraction cuts cached class, why,
  pending and disagreement reads that consulted that index, even when the old verdict atom
  itself did not change. Updating the index and event must be atomic or readers must fail
  closed; otherwise a cached or concurrent read could miss the retraction.
* **Expiry:** the answer depends on time as well as the event. No write occurs at expiry,
  so an atom dependency alone cannot invalidate a cached answer. Cache entries must expire
  no later than the earliest relevant candidate expiry, or depend on a clock resource that
  invalidates at that instant. If neither guarantee is available, do not cache such reads.
  This applies to aggregate pending and disagreement reads too.
* **Content digest:** the decision depends on the current exact content bytes (or a trusted
  digest derived from them) and on verdicts indexed by that digest. An edit cuts the content
  dependency and selects a different digest's candidates; it must not reuse the old result
  or follow the last-digest pointer as an answering dependency. Old atoms remain readable as
  history without covering the new bytes.

Implementation needs tests for expiry boundaries and clock failures, retraction authority,
ordering and concurrent writes, legacy migration, cache invalidation including aggregates,
changed bytes, and reservation behavior. Output changes also require the checks in
[ACCESSIBILITY.md](../ACCESSIBILITY.md).

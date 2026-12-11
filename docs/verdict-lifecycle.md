# Design: verdict retraction, expiry, and content binding

Status: accepted 2026-12-11 and implemented in 0.5.0 (ledger #4931): the recommended choice
on each decision below, with the retraction record naming the target's revision.

## Today's behavior

Person and model verdict atoms are already keyed by the content digest:
`urn:file:person/{principal}/{q}/{digest}.ttl` and
`urn:file:model/{q}/{classifier}/{digest}.ttl` (see `src/atoms.rs`). The person
key is a digest of the principal IRI. Atoms contain a `dcterms:identifier` digest,
but the stored verdict parser does not validate it. `gather` first reads current-digest
atoms, then follows person and model `last` pointers for the item and can add an
old-digest answer as `Producer::Stale`, ranked below bayes. Retraction and expiry
are not represented.

Content binding adds verification, not merely another digest-keyed path: validate the
algorithm and digest on writes against the exact bytes judged, and on reads against the
requested digest and atom name. Reject or quarantine inconsistent legacy atoms instead of
silently accepting them. Retiring the stale path would additionally stop old bytes from
answering for an edited item; retaining it would preserve an explicitly stale fallback.
Neither choice makes a digest proof of who produced a verdict or of its signature.

## Proposed fields and names

These are proposed IRIs, not existing endpoints. Names are singular and type first;
all variable partitions are keyed by name. `{d}` is a validated lowercase BLAKE3 hex
digest, `{q}` a question name, and `{a}` an encoded authority key. Any event key `{e}`
must be unique and durable, not an untrusted timestamp. The exact encoding and ACLs
need implementation review.

* A verdict event is `urn:iki:judge:verdict:question:{q}:authority:{a}:digest:{d}:event:{e}`.
  Its `urn:iki:judge:vocab:contentDigest` predicate holds `b3:{d}`, binding the
  verdict to the exact bytes, independently of item IRI and classifier version.
* A retraction is `urn:iki:judge:retraction:question:{q}:authority:{a}:digest:{d}:event:{e}`.
  Its `urn:iki:judge:vocab:retracts` predicate names exactly one earlier verdict IRI.
  It has no label; a replacement is a separate verdict. Validate the question, digest,
  target, and authorization; reject missing targets, cycles and retractions of
  retractions. The recommendation on authority is below. Retraction is permanent.
* A labeled verdict may carry `urn:iki:judge:vocab:expires` with an `xsd:dateTime`
  UTC instant. It answers strictly before that instant. Absence means no expiry;
  malformed instants are rejected. Capture one time per evaluation and fail the read
  if time is required but unavailable.

If an append-only store is chosen, a discovery resource can be named
`urn:iki:judge:retraction:question:{q}:authority:{a}:digest:{d}`. If a record beside
an atom is chosen, its deterministic name must include the target's complete identity;
for example the event-shaped retraction name above with `{e}` derived from the target.
Storage paths and the mapping from these IRIs to atoms are implementation choices, not
implicit extra resources. All emitted graphs must use named nodes, never blank nodes.

## Eligibility and precedence

For the requested question and digest, a labeled verdict is eligible only when its digest
matches, it is not retracted and it has not expired. A retraction never answers; an
unparsed model verdict has no label and cannot answer. Show ineligible verdicts in `why`
with their reason, but exclude them from decisions and disagreements. If the selected
store retains multiple verdicts per authority, select the latest eligible one using a
durable authority order; retraction or expiry may reveal an earlier eligible verdict.
The current person atom instead stores only the latest correction, so revealing an older
one requires history that does not exist there today.

Rank eligible candidates as today: caller's person corridor, shared person corridor,
mapping, current model then previous models, confident bayes, then pending. An expired
or retracted person falls through to the next person or producer; an expired or retracted
model falls through to the next model or bayes. Mapping and bayes are computed for the
current content, not recorded verdicts governed by these fields. A correction resolves a
disagreement only while an eligible person verdict decides. Under the recommended stale
choice below, old-digest verdicts can be shown as marked history but cannot answer or
count as disagreements. An edit can still yield a current mapping or bayes answer;
otherwise it is pending. Existing reservation and idempotency rules must prevent expiry
or retraction from accidentally authorizing a second paid model call.

## Dependencies and invalidation

* **Retraction:** a deterministic retraction record beside each verdict can be read by
  `gather` even when absent. A read of a missing name records a dependency on that name;
  writing the record there cuts its readers, so a separate index is not needed for this
  lookup. This depends on all decision and aggregate paths actually reading that name
  through the kernel, including missing reads. An append-only event store instead needs
  a discoverable, consistently updated partition or index: appending an event at an
  unknown name alone cannot cut a reader of the old verdict. Updates must be atomic or
  readers must fail closed so no read misses a committed retraction.
* **Expiry:** no write occurs at the boundary. Use core's
  `Representation::cacheable_until(deadline)` with the earliest future expiry of any
  relevant candidate whose expiry could change the result or its explanation, including
  candidates considered for disagreements. Re-evaluate at the boundary; a passed expiry
  is not a future deadline. The resulting `Expiry::At` propagates through compositions,
  including pending and disagreements, when they read these representations. Aggregates
  that gather directly must apply the earliest relevant deadline themselves. Preserve any
  stricter upstream expiry; if time or safe deadline propagation is unavailable, fail the
  read or leave it uncached as appropriate.
* **Content digest:** depend on current content or a trusted digest derived from its exact
  bytes and on the named current-digest verdicts. An edit cuts the content dependency and
  selects different candidates. With stale retired, do not follow `last` as an answering
  dependency. Old atoms remain available as history, not coverage of new bytes.

Migration must validate legacy identifiers against their paths and available content,
retain provenance, and treat legacy verdicts as having neither expiry nor retraction.
Readers and any required history or discovery mechanism must be ready before new writers;
an absent index during migration must not be mistaken for proof of no retraction.
Implementation needs tests for expiry boundaries and clock failures, authority, concurrent
writes, missing-name invalidation, migration, aggregates, changed bytes and reservations.
Output changes also require the checks in [ACCESSIBILITY.md](../ACCESSIBILITY.md).

## Decisions

* **Stale:** retire `Producer::Stale`, or keep it ranked below bayes with an explicit old
  digest. Keeping it offers continuity when no current answer exists but lets old bytes
  answer for new content. Recommend retiring it to make digest binding unambiguous; retain
  marked history in `why` and expect more pending items.
* **Store:** use an append-only event store, or put a deterministic retraction record beside
  the existing atom. Events preserve history and allow earlier eligible verdicts to reappear,
  but require durable ordering, discovery, migration and concurrency control. A neighboring
  record reuses known names and missing-read invalidation, but current mutable person atoms
  need stable target identity and cannot recover overwritten history. Recommend the adjacent
  record for the first implementation, with immutable target identity and explicit handling
  of replacements; choose events if restoring earlier verdicts is a requirement.
* **Authority:** allow only the verdict's authority to retract, or also allow curators.
  Same-authority retraction limits cross-corridor control; curator retraction permits urgent
  correction when an authority is unavailable but requires an auditable delegation and ACL.
  Recommend same authority first, including the judge for model verdicts; design curator
  authority separately rather than silently granting it.
* **Caching:** cap cache lifetime at the earliest relevant expiry using
  `cacheable_until`, or leave expiring reads uncached. The deadline preserves caching but
  requires reliable clock and propagation; uncached reads are simpler but cost more.
  Recommend the deadline with the safeguards above, falling back to uncached reads when
  safe caching cannot be established.

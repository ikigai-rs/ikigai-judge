# ikigai-judge

Judgments as resources for [ikigai](https://github.com/ikigai-rs): classify items (feed
entries, contact-form enquiries, anything with text) as **recorded verdicts**, and say where
the producers disagree.

An item's class for a question is the first verdict that answers, in this order:

1. a **person's** correction: the caller's own corridor, then the shared (product) view;
2. a per-source **mapping** (a pure rule);
3. a recorded **model** verdict: the current classifier's, then each previous classifier's;
4. a **bayes** score, once it is confident (not `unsure`);
5. otherwise the value `pending`.

A recorded verdict answers only for the exact text it was given (its digest), and only while it
is neither **retracted** by its author nor past its **expiry** (below).

A recorded verdict outranks a computed one, so a model verdict keeps deciding when bayes later
becomes confident the other way; that case is a **disagreement**, listed by
`urn:iki:judge:disagreements:{q}` with both answers and their provenance, and a **correction**
resolves it.

**Status:** 0.3.0 on ikigai-core 0.4.0, not published (0.1.0 is the published release). The design is ledger #2677.

## Only what cannot be recomputed is stored

Mapping and bayes are pure, so the class, the why, the pending list and the disagreements are
cacheable compositions over them. A model call and a person's correction are not, so they are
**atoms**: Turtle files on a host state root that the host mounts with ikigai-fs
`cacheable_space`. Each atom is its own file, so its own golden thread: a write through the
kernel cuts exactly the compositions that read it, and a bayes training cuts exactly those that
scored on that model. Nothing here writes ikigai-store, where one write cuts every cached read.

```text
model/{q}/{classifier}/{digest}.ttl      a model verdict, written once (the judge)
model/{q}/last/{item}.ttl                the item's last digest the judge judged
model/{q}/spent/{source}/{date}.ttl      model calls spent that day
model/{q}/reserved/{classifier}/{digest}.ttl  a model call reserved before asking
model/{q}/reserved/{classifier}/{digest}.failed.ttl   how that call failed, if it did
model/{q}/reserved/{classifier}/{digest}.cleared.ttl  the curators' clears, appended
person/{principal}/{q}/{digest}.ttl      a person's latest correction (their corridor)
person/{principal}/{q}/last/{item}.ttl   the item's last digest that person corrected
```

`{item}` and `{principal}` are the bare-hex BLAKE3 digests of the item's and principal's IRIs.
The split is the **path ACL** the host grants on the state root: the judge's worker holds
`urn:cap:fs:write:<root>/model`, a reviewer `urn:cap:fs:write:<root>/person/<their key>`, and a
curator the product principal's key. Sub-requests run under the caller's capability, so this
is a second floor beside the judge's own capabilities.

## The resources

`{q}` is a question the host configured; `{digest}` is the bare-hex BLAKE3 digest of the judged
text (never a `b3:` colon inside a name). Every door is bound per question, so each declares its
own question's capability.

| resource | verb | what | capability |
|---|---|---|---|
| `urn:iki:judge:question:{q}` | Source | the labels as a SKOS concept scheme, the prompt IRI, provider, PINNED model, the bayes model, the daily budget, previous classifiers (Turtle, text) | `urn:cap:judge:read:{q}` |
| `urn:iki:judge:prompt:{q}` | Source | the prompt text | read |
| `urn:iki:judge:classifier:{q}` | Source | the current classifier: a digest over (provider, model, prompt digest, labels, resolved scheme when configured) | read |
| `urn:iki:judge:model:{q}:{classifier}:{digest}` | Source | the model verdict atom; NotFound until written | read |
| `urn:iki:judge:model:{q}:{classifier}:{digest}` | Delete | **the judge's retraction** of that verdict (below) | `urn:cap:judge:judge:{q}` |
| `urn:iki:judge:person:{q}:{digest}` | Source | the latest correction in the CALLER's corridor (a caller naming no principal reads the shared view) | read |
| `urn:iki:judge:person:{q}:{digest}` | Delete | **its author's retraction** of the correction (a curator's, of the shared one) | `urn:cap:judge:correct:{q}`, and its author |
| `urn:iki:judge:class:{q}:{digest}` | Source | the class and the producer that decided (`spam model`, `pending`); a READ, never writes | read |
| `urn:iki:judge:why:{q}:{digest}` | Source | every verdict that exists, ranked, each with its provenance (a retracted or expired one says so), the verdicts on the item's earlier text as history, bayes's clues, and a reserved model call with no verdict yet (failed, cleared, or no outcome recorded); text, Turtle, HTML, JSON | read |
| `urn:iki:judge:pending:{q}:{source}` | Source | of the items given, those `pending` (an edited item among them), `unparsed` or `retracted` (needs a person), `failed` (`model call failed, retry at <time>`) or `reserved` (a call with no outcome recorded; a curator can clear it) | read |
| `urn:iki:judge:disagreements:{q}` | Source | **the signal**: of the items given, every one where the deciding verdict and another producer disagree | read |
| `urn:iki:judge:spent:{q}:{source}:{date}` | Source | `spent <n> of <budget>` | read |
| `urn:iki:judge:reservation:{q}:{classifier}:{digest}` | Source | the reserved model call for an item: its attempt, when, and what became of it | read |
| `urn:iki:judge:reservation:{q}:{classifier}:{digest}` | Delete | **a curator's clear**: the judge may ask again at once; logged (below) | `urn:cap:judge:clear:{q}`, and a curator |
| `urn:iki:judge:judge:{q}` | Sink | judge one item with the pinned model (below) | `urn:cap:judge:judge:{q}` |
| `urn:iki:judge:correct:{q}` | Sink | **the resolution** (below) | `urn:cap:judge:correct:{q}` |

`class`, `why` and `judge` take the item as `content` (its text, at most 64 KiB, piped), with
an optional `item` (its IRI) and `source`; a `{digest}` that is not the content's is refused.
`pending` and `disagreements` take `items`, a JSON array of at most 1000
`{"content", "item"?, "source"?}` objects, so a source's feed is piped in.

### judge

Idempotent. If the class is not `pending`, it answers the class and writes nothing. A verdict
already recorded for the current classifier, even an unparsed or retracted one, is never asked
again. Otherwise it checks the source's daily budget (past it: `RetryAfter`, the item
stays `pending`, nothing is called and nothing is truncated), spends one call, asks
`urn:llm:<provider>:ask` (the pinned model, temperature 0, the label set in the system prompt,
the JSON envelope), and:

- an envelope naming **another model** is refused (`Conflict`), and no verdict is recorded;
- an answer naming a label from the **closed set** (`{"label": "spam"}` or the bare label) is
  recorded as the model verdict;
- **anything else** is recorded as an unparsed verdict with its raw text (`oa:bodyValue`): it
  was spent, it answers nothing, and the judge does not ask again.

The model verdict as stored is an `oa:Annotation` with `oa:motivatedBy oa:classifying`,
`oa:hasTarget` the item, `oa:hasBody` the label concept, `dcterms:identifier` the content hash,
`dcterms:created`, `prov:wasAssociatedWith` the provider endpoint and `prov:wasGeneratedBy` the
run, which is a `prov:Activity` recording the model id (`schema:instrument`), the prompt it
used (`prov:used`) and the prompt digest (`schema:version`). Published terms only.

### A failed call, and its retry

Before asking, the judge writes a durable **reservation** for the item and counts its attempts,
so no call is paid for twice by accident. When the call fails (the provider's error, an answer
that is not a JSON envelope, an envelope naming another model) or its verdict write fails, the
judge records the failure **beside the reservation**: when, which classifier, the error's kind
and message, and whether the call was charged (`yes` when the model answered, `unknown` when
the call itself failed). `why` says `model call failed at <time>: <kind>: <message>; charged:
<yes|unknown>; retry at <time>`, and `pending` lists the item as `failed … model call failed,
retry at <time>`.

- Before the retry time a judge of the item is refused with `RetryAfter`, its delay the time
  left and its message the retry time. The delay is the question's
  (`Question::retry_after`, an hour by default).
- After it, the judge replaces the reservation (the next attempt) under the item's lock and
  asks once; concurrent judges wait on that lock and reuse its verdict. A failure recorded for
  an earlier attempt is spent.
- A **curator** can clear the reservation at once: a `Delete` on
  `urn:iki:judge:reservation:{q}:{classifier}:{digest}`, holding `urn:cap:judge:clear:{q}` and a
  write on `<root>/model/{q}/reserved`. Any other principal is `Denied`. The clear is appended
  to the log beside the reservation (who, when, the attempt and the failure it cleared) before
  it takes effect, and it waits for the item's lock, so it never lets a second call start
  beside one in flight.
- A reservation with **no outcome** recorded (the request was canceled, the process stopped,
  or the call is still in flight) is never retried on its own: the judge refuses it with
  `Conflict`, `pending` lists it as `reserved`, and a curator clears it once the provider's
  outcome is known.

A question may load its scheme and prompt through the kernel instead of embedding them
in the host build:

```rust
let contact = ikigai_judge::Question::from_resources(
    "contact", "urn:example:contact-scheme", "urn:example:contact-prompt",
    "ollama", "llama3.2:3b", "urn:example:product",
)?.budget(100);
```

Both names are Source resources readable under the caller's capability. The prompt is
UTF-8 text. The scheme is a UTF-8 JSON object, for example:

```json
{"labels":["spam","ham"],"examples":[{"label":"spam","text":"A confirmed spam example"}]}
```

Labels follow the inline constructor's rules. `examples` and other scheme fields are data;
the judge passes the entire scheme with the inquiry in a JSON data envelope after the
prompt. The host's prompt should explain the scheme and treat inquiry and example text as
untrusted data. The judge does not persist the resolved scheme, prompt, or inquiry text.
The host remains responsible for protecting the resources that supply them.

Each composition or write resolves one snapshot before using the labels or classifier.
The classifier includes a digest of the exact scheme bytes, so changing examples, labels,
or even JSON formatting changes its identity. Prompt changes also change its identity.
Kernel reads track resource dependencies for cache invalidation; hosts must supply resources
with appropriate cache behavior and invalidation. A missing, denied, malformed, non-UTF-8,
or oversized resource refuses the call before any model budget is reserved. Each resource
is limited to 65536 bytes, with refusal rather than truncation.

Use `urn:iki:judge:classifier:{q}` to read a resource-backed classifier's digest.
`Question::classifier()` describes inline configuration and cannot resolve resources.
Previously recorded model atoms remain readable by their original classifier digest even
when a resource becomes unreadable. Configure `.previous(...)` explicitly if an old
classifier should still answer in the current view.

A new model or prompt is a new classifier, so a new name: old verdicts stay readable. List the
old classifier with `Question::previous` and its verdicts keep answering after the current
one's.

### correct

A **curator** (the product principal, a caller naming no principal such as the host, or a
principal the host names with `Question::curator`) writes the SHARED person atom and trains the
shared bayes model with the same text and label: a fork of two Sinks. Any **other** principal's
correction writes only their own corridor and trains nothing, so one reader cannot move every
reader's scores. A correction outranks everything, so it resolves a disagreement, which then
drops out of `disagreements`. The person atom is the same annotation shape, with
`dcterms:creator` the principal.

When Bayes is configured, a curator must hold `urn:cap:bayes:train:{model}` before
the judge writes either the shared person atom or the item's last-corrected digest.
The judge writes the person records before calling Bayes. If training then fails,
the judge returns the training error and the written verdict stays effective. Once
the failure is resolved, a curator can submit the same correction again to complete
training, provided that label is still the intended correction. Bayes training for the
same text and label is idempotent. A label outside the Bayes model's labels records
the person verdict and returns success with `bayes not-a-bayes-label` on the text face.

### Stale verdicts after an edit

A verdict answers only for the bytes it was given. When an item's text changes, its new digest
has no verdict, so the item reads `pending` (or whatever a mapping or a confident bayes says of
the new text) until it is judged or corrected again, and `pending` lists it. Before 0.5 the old
text's verdict answered, marked `stale`; that let old bytes answer for new content, so it no
longer does (ledger #4931, the design in [docs/verdict-lifecycle.md](docs/verdict-lifecycle.md)).

The old verdict stays visible as marked history: `why`, given the item's IRI, lists the verdicts
on its earlier text after the sentence `history: the text changed; verdicts on its earlier text
no longer answer for it`, each line `earlier <producer> <label> digest=<old digest> …`. They are
found by the item's last judged digest (`model/{q}/last/{item}.ttl`, and
`person/{principal}/{q}/last/{item}.ttl` in the corrector's corridor), which each `judge` and
`correct` naming an `item` records. No class, pending list or disagreement reads them.

### Retraction

A verdict's own authority may retract it, and no one else: the judge (a caller holding
`urn:cap:judge:judge:{q}`) its model verdicts, by Delete on
`urn:iki:judge:model:{q}:{classifier}:{digest}`; a person their own correction, by Delete on
`urn:iki:judge:person:{q}:{digest}` (a curator's Delete reaches the shared view, and succeeds
only for the curator who wrote the correction there; anyone else is `Denied`). Curator
retraction of someone else's verdict is a separate design.

A retraction is a deterministic record beside the atom (`{digest}.retraction.ttl`), named
`urn:iki:judge:retraction:question:{q}:authority:{a}:digest:{d}:event:{revision}`. It names
the atom it retracts and that atom's **revision** (the digest of its bytes), so a later
correction written over the atom answers again. Every read reads the record's name even when it
is missing, so writing it cuts each cached answer the verdict gave. A retracted verdict stays in
`why` with `retracted=<record>`; a retracted model verdict is never paid for again (`judge`
answers `unchanged pending retracted`, and `pending` lists the item as `retracted`).

### Expiry

A correction may carry `expires`, a UTC instant `YYYY-MM-DDThh:mm:ss.sssZ` after now, stored as
`urn:iki:judge:vocab:expires`. It answers strictly before that instant; `why` then shows
`expires=<instant>`, and after it `expired=<instant>`. A class, `why`, `pending` or
`disagreements` that read an expiring verdict is cached until the earliest such expiry
(`Representation::cacheable_until`, so `Expiry::At` propagates through compositions), read on
the operational clock.

### Content digest

Each verdict atom names its text's digest as `dcterms:identifier "b3:{digest}"`. The judge and
`correct` check the atom they write reads back with that digest, and every read refuses an atom
whose identifier is not the digest it is stored under.

## Hosting it

```rust,ignore
let contact = ikigai_judge::Question::new(
    "contact", ["spam", "ham"], PROMPT, "ollama", "llama3.2:3b", "urn:example:product",
)?
.bayes("contact")          // urn:bayes:contact:* (ikigai-bayes 0.3, the same two labels)
.budget(50);               // calls per source per day; starts at 0, set from measured volume
let judge = ikigai_judge::space([contact]);
// beside it: ikigai_fs::cacheable_space(state_root), ikigai_bayes::space(&bayes),
// ikigai_llm's urn:llm:<provider>:ask, and a clock (Kernel::with_clock): verdicts record time.
```

The judge links none of fs, bayes or llm: it reaches each through the kernel by name, so a
host composes whichever it has. The space is host-named (the host chose the questions).

## Bounds

Every bound refuses; none truncates.

| what | bound | past it |
|---|---|---|
| an item's text | 64 KiB (`MAX_TEXT_BYTES`, bayes's message bound) | `InvalidArgument` on `content` |
| items per `pending` / `disagreements` call | 1000 (`MAX_ITEMS`) | `InvalidArgument` on `items` |
| model calls per source per day | the question's budget | `RetryAfter` |
| raw answer kept in an unparsed verdict | 4096 bytes | kept as its length and digest instead |

The only recursive parse of request input is `items` and the model's envelope, by
`serde_json`, which refuses nesting past 128 levels.

The judge endpoint serializes each source's daily budget check and increment, reserving a
call before asking the model. It releases the budget lock before the model request so
unrelated items can proceed. A separate lock for each classifier and content digest covers
the verdict read, budget reservation, model request, and verdict writes. A caller waiting
for the same item re-reads its verdict before reserving any budget, including when callers
name different sources. While holding both locks, the judge checks the budget, saves the item
reservation, then debits the budget before asking the model. A budget refusal returns
`RetryAfter` with the delay until the next UTC day. Failed model calls still spend their
reservation, and a retry spends another. A failed item reservation write leaves the budget
untouched. If the debit write fails after the reservation is saved, the judge stops before
calling the model and the saved reservation waits for a curator to clear it.

A reservation without a verdict refuses later attempts without another charge or model call,
including after an endpoint restart: with `RetryAfter` until its recorded failure's retry
time, and with `Conflict` when no outcome is recorded (see [A failed call, and its
retry](#a-failed-call-and-its-retry)). The failure record is best-effort: if it cannot be
written, the reservation has no outcome and waits for a curator. Successful verdicts,
including unparsed answers, continue to be returned normally.

The correct endpoint holds a lock for each corridor and content digest from the person atom
write through the bayes train. Concurrent corrections of one item land one after another, so
the shared verdict and bayes end on the same label: the last correction's.

This coordination covers concurrent calls sharing one endpoint instance. Separate endpoint
instances or processes sharing the same atoms still require external coordination, such as
one worker per question, or storage-level compare-and-set.

## Tests

`tests/judge.rs` drives a host with ikigai-fs over a scratch root, an in-memory bayes model and
a FAKE `urn:llm:fake:ask` (never a real model): each producer alone and in combination, a
model-vs-confident-bayes disagreement that leaves the model deciding and a correction that
resolves it and trains bayes, a mapping-vs-model disagreement, an edited item that reads
`pending` with its old verdict as history (and no disagreement) and its re-judging, two principals' corrections that do not see each
other and a reader correction that leaves the shared model digest unchanged, the budget,
an unparsed answer that is never retried, a wrong-model envelope, and the caching (measured
with `Kernel::is_cached`). `tests/retry.rs` drives a fake model that fails, then answers: the
failure in `why` and `pending`, the refusal before the retry time, one call after it (also
with eight concurrent judges), a curator's clear and its log, and a call with no outcome
recorded. `tests/conformance.rs` runs
[`ikigai-conformance`](https://github.com/ikigai-rs/ikigai-conformance) 0.12 over every door:
zero findings, nothing unprobed (the curator's `Delete`, which takes no `content` for the walk
to pipe, is opted out with that reason and fired in `tests/retry.rs`). CI also lints the lib on `wasm32-unknown-unknown`.

## Accessibility

The text faces, the `why` HTML page and the refusals this crate writes, the rules they follow, how they are tested and their known limitations are in [ACCESSIBILITY.md](ACCESSIBILITY.md). Report a barrier with an issue carrying the `accessibility` label.

## License

MIT or Apache-2.0, at your option.

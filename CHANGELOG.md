# Changelog

## 0.5.0

The verdict lifecycle (ledger #4931, designed in `docs/verdict-lifecycle.md`, ledger #4920).

- **Behavior change: a verdict on an item's old text no longer answers after an edit.** The
  item reads `pending` (or a mapping's or a confident bayes's answer for the new text) until it
  is judged or corrected again. Why: a verdict is bound to the exact bytes it was given, and
  letting old bytes answer for new content made that binding ambiguous. The old verdict stays
  visible in `why` as marked history. `Producer::Stale` is removed; the class no longer says
  `<label> stale <digest>`, its JSON has no `stale`/`staleFrom`, and `pending` no longer lists
  `stale` items (they are `pending`).
- Retraction: the judge retracts a model verdict (Delete on `urn:iki:judge:model:…`), a person
  their own correction (Delete on `urn:iki:judge:person:…`); anyone else is Denied. Recorded
  beside the atom, naming the revision it retracts, so a later correction answers again.
- Expiry: `correct` takes `expires`; an expiring answer, and `why`, `pending` and
  `disagreements` over it, is cached until the earliest expiry (`cacheable_until`).
- A stored verdict whose `dcterms:identifier` is not the digest it is stored under is refused.
- Builds for wasm32 again on a fresh resolve.

Upgrade: verdicts stored by older releases have no retraction or expiry and stay valid; nothing
persisted changes shape.

## 0.4.0

- The judge moved to ikigai-core 0.5.7, which enables clean reuse by default.

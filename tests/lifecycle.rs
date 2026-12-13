//! The verdict lifecycle (docs/verdict-lifecycle.md, ledger #4931): a retraction by the
//! verdict's own authority, recorded beside it; a correction after a retraction; expiry and
//! the cache deadline it sets; a stored atom whose digest is not its path's. A fake
//! `urn:llm` endpoint, never a real model.

mod common;

use std::time::Duration;

use common::*;
use ikigai_core::{Capability, Error, Expiry, Time, Verb};
use serde_json::json;

const TEXT: &str = "can we meet on tuesday to review the draft";
const CAROL: &str = "urn:example:carol";

fn digest() -> String {
    ikigai_judge::digest_hex(TEXT.as_bytes())
}

fn model_iri(h: &Host) -> String {
    let classifier = h.text(Verb::Source, &format!("urn:iki:judge:classifier:{Q}"), &[]);
    format!("urn:iki:judge:model:{Q}:{classifier}:{}", digest())
}

fn person_iri() -> String {
    format!("urn:iki:judge:person:{Q}:{}", digest())
}

fn pending(h: &Host) -> String {
    h.text(
        Verb::Source,
        &format!("urn:iki:judge:pending:{Q}:form"),
        &[("items", &json!([{ "content": TEXT }]).to_string())],
    )
}

#[test]
fn the_judges_retraction_stops_its_verdict_answering_and_cuts_the_cached_class() {
    let h = Host::new();
    h.judge(TEXT, &[]).unwrap();
    let probe = request(Verb::Source, &class_iri(TEXT), &[("content", TEXT)]);
    let root = Capability::root();
    assert_eq!(h.class(TEXT, &[]), "spam model\n");
    assert!(
        h.kernel.is_cached(&probe, &root),
        "cached before the retraction"
    );

    let out = h.text_as(&h.worker(), Verb::Delete, &model_iri(&h), &[]);
    assert!(out.starts_with("retracted urn:iki:judge:model:"), "{out}");
    assert!(
        out.contains(&format!(
            "record urn:iki:judge:retraction:question:{Q}:authority:judge:digest:{}:event:",
            digest()
        )),
        "{out}"
    );
    assert!(
        !h.kernel.is_cached(&probe, &root),
        "writing the record cuts the class that read its missing name"
    );
    assert_eq!(h.class(TEXT, &[]), "pending\n");
    let why = h.text(Verb::Source, &why_iri(TEXT), &[("content", TEXT)]);
    assert!(why.contains(" model spam "), "still shown: {why}");
    assert!(why.contains("retracted=urn:iki:judge:retraction:"), "{why}");
    assert!(!why.contains("(decided)"), "{why}");

    // Never paid for twice: the judge does not ask again, and pending says a person is needed.
    let out = String::from_utf8(h.judge(TEXT, &[]).unwrap().bytes).unwrap();
    assert_eq!(out, "unchanged pending retracted\n");
    assert_eq!(h.fake.calls(), 1);
    assert!(pending(&h).contains(&format!("{} retracted ", digest())));

    // Retracting again changes nothing.
    h.text_as(&h.worker(), Verb::Delete, &model_iri(&h), &[]);
    assert_eq!(h.class(TEXT, &[]), "pending\n");
}

#[test]
fn only_the_same_authority_retracts() {
    let h = Host::with(question().curator(CAROL));
    h.judge(TEXT, &[]).unwrap();
    // A reader holds no judge grant: the kernel refuses a retraction of the model's verdict.
    assert!(matches!(
        h.issue_as(&h.reader(ALICE), Verb::Delete, &model_iri(&h), &[]),
        Err(Error::Denied(_))
    ));
    // Another curator cannot retract the product's correction someone else wrote.
    h.correct_as(&h.curator(PRODUCT), TEXT, "ham", &[]);
    assert!(matches!(
        h.issue_as(&h.curator(CAROL), Verb::Delete, &person_iri(), &[]),
        Err(Error::Denied(_))
    ));
    // The judge's worker holds no correct grant: it cannot retract a person's verdict.
    assert!(matches!(
        h.issue_as(&h.worker(), Verb::Delete, &person_iri(), &[]),
        Err(Error::Denied(_))
    ));
    assert_eq!(h.class(TEXT, &[]), "ham person-shared\n");

    // Its author can, under the narrow published grants.
    h.text_as(&h.curator(PRODUCT), Verb::Delete, &person_iri(), &[]);
    assert_eq!(
        h.class(TEXT, &[]),
        "spam model\n",
        "the model answers again"
    );
    // A reader retracts in their own corridor.
    h.correct_as(&h.reader(ALICE), TEXT, "ham", &[]);
    assert_eq!(h.class_as(&h.reader(ALICE), TEXT, &[]), "ham person\n");
    h.text_as(&h.reader(ALICE), Verb::Delete, &person_iri(), &[]);
    assert_eq!(h.class_as(&h.reader(ALICE), TEXT, &[]), "spam model\n");
}

#[test]
fn a_correction_after_a_retraction_answers() {
    let h = Host::new();
    let curator = h.curator(PRODUCT);
    h.correct_as(&curator, TEXT, "ham", &[]);
    h.text_as(&curator, Verb::Delete, &person_iri(), &[]);
    // The curator's correction trained bayes, which now decides; the correction does not.
    assert_eq!(h.class(TEXT, &[]), "ham bayes\n");
    // The record names the revision it retracted; a correction is a new revision.
    h.clock.advance(Duration::from_millis(1));
    h.correct_as(&curator, TEXT, "spam", &[]);
    assert_eq!(h.class(TEXT, &[]), "spam person-shared\n");
}

#[test]
fn an_expired_correction_stops_answering_at_its_deadline_and_so_do_compositions() {
    let h = Host::new();
    h.fake.answer("{\"label\": \"spam\"}");
    h.judge(TEXT, &[]).unwrap();
    let deadline = NOW + 3_600_000;
    h.correct_as(
        &h.curator(PRODUCT),
        TEXT,
        "ham",
        &[("expires", "2026-10-31T11:50:17.123Z")],
    );
    let class = h
        .issue_as(
            &Capability::root(),
            Verb::Source,
            &class_iri(TEXT),
            &[("content", TEXT)],
        )
        .unwrap();
    assert_eq!(class.bytes, b"ham person-shared\n");
    assert_eq!(class.expiry, Expiry::At(Time::from_millis(deadline)));
    let items = json!([{ "content": TEXT }]);
    let signal = h
        .issue_as(
            &Capability::root(),
            Verb::Source,
            &format!("urn:iki:judge:disagreements:{Q}"),
            &[("items", &items.to_string())],
        )
        .unwrap();
    assert_eq!(
        signal.bytes, b"",
        "the correction resolves the disagreement"
    );
    assert_eq!(
        signal.expiry,
        Expiry::At(Time::from_millis(deadline)),
        "a composite over it expires too"
    );

    h.clock.advance(Duration::from_secs(3600));
    assert_eq!(
        h.class(TEXT, &[]),
        "spam model\n",
        "it answers strictly before"
    );
    let why = h.text(Verb::Source, &why_iri(TEXT), &[("content", TEXT)]);
    assert!(why.contains("expired=2026-10-31T11:50:17.123Z"), "{why}");
    let without = h.class(TEXT, &[]);
    assert_eq!(without, "spam model\n");

    // An expiry that has passed, or is no instant, is refused at the door.
    for bad in ["2026-10-31T00:00:00.000Z", "tomorrow"] {
        assert!(matches!(
            h.issue_as(
                &h.curator(PRODUCT),
                Verb::Sink,
                &format!("urn:iki:judge:correct:{Q}"),
                &[("content", TEXT), ("label", "ham"), ("expires", bad)],
            ),
            Err(Error::InvalidArgument { ref name, .. }) if name == "expires"
        ));
    }
}

#[test]
fn an_expiring_answer_reaches_pending() {
    let h = Host::new();
    // A reader's correction trains nothing, so after it expires nothing else answers.
    let alice = h.reader(ALICE);
    h.correct_as(
        &alice,
        TEXT,
        "ham",
        &[("expires", "2026-10-31T10:50:18.123Z")],
    );
    let rep = h
        .issue_as(
            &alice,
            Verb::Source,
            &format!("urn:iki:judge:pending:{Q}:form"),
            &[("items", &json!([{ "content": TEXT }]).to_string())],
        )
        .unwrap();
    assert_eq!(rep.bytes, b"");
    assert_eq!(rep.expiry, Expiry::At(Time::from_millis(NOW + 1000)));
    h.clock.advance(Duration::from_secs(1));
    let after = h.text_as(
        &alice,
        Verb::Source,
        &format!("urn:iki:judge:pending:{Q}:form"),
        &[("items", &json!([{ "content": TEXT }]).to_string())],
    );
    assert!(after.contains(&format!("{} pending ", digest())), "{after}");
}

#[test]
fn a_stored_verdict_whose_identifier_is_not_its_digest_is_refused() {
    let h = Host::new();
    let other = "another text entirely";
    h.correct_as(&Capability::root(), other, "ham", &[]);
    let key = ikigai_judge::digest_hex(PRODUCT.as_bytes());
    let od = ikigai_judge::digest_hex(other.as_bytes());
    let from = format!("urn:file:person/{key}/{Q}/{od}.ttl");
    let atom = h.text(Verb::Source, &from, &[]);
    // Moved to answer for TEXT: renamed, but still naming the other text's digest.
    let moved = atom.replace(
        &format!("person:{Q}:{od}>"),
        &format!("person:{Q}:{}>", digest()),
    );
    assert!(moved.contains(&format!("dcterms:identifier \"b3:{od}\"")));
    let to = format!("urn:file:person/{key}/{Q}/{}.ttl", digest());
    h.text(Verb::Sink, &to, &[("content", &moved)]);
    let refused = h.issue_as(
        &Capability::root(),
        Verb::Source,
        &class_iri(TEXT),
        &[("content", TEXT)],
    );
    match refused {
        Err(e) => assert!(e.to_string().contains("refused"), "{e}"),
        Ok(r) => panic!("answered {:?}", String::from_utf8(r.bytes)),
    }
}

#[test]
fn emitted_graphs_have_no_blank_nodes() {
    let h = Host::new();
    let item = ("item", "urn:example:item:7");
    h.judge(TEXT, &[item]).unwrap();
    h.text_as(&h.worker(), Verb::Delete, &model_iri(&h), &[]);
    let edited = "can we meet on friday to review the draft";
    h.correct_as(&Capability::root(), edited, "ham", &[item]);
    let key = ikigai_judge::digest_hex(PRODUCT.as_bytes());
    let classifier = h.text(Verb::Source, &format!("urn:iki:judge:classifier:{Q}"), &[]);
    let graphs = [
        h.text(
            Verb::Source,
            &why_iri(edited),
            &[("content", edited), item, ("as", "text/turtle")],
        ),
        h.text(
            Verb::Source,
            &format!(
                "urn:file:model/{Q}/{classifier}/{}.retraction.ttl",
                digest()
            ),
            &[],
        ),
        h.text(
            Verb::Source,
            &format!(
                "urn:file:person/{key}/{Q}/{}.ttl",
                ikigai_judge::digest_hex(edited.as_bytes())
            ),
            &[],
        ),
    ];
    assert!(graphs[0].contains(":earlier:1>"), "{}", graphs[0]);
    for g in graphs {
        assert!(
            !g.contains("_:") && !g.contains('['),
            "a blank node in\n{g}"
        );
    }
}

#[test]
fn the_why_page_puts_history_under_its_own_heading_and_says_retracted_in_words() {
    let h = Host::new();
    let item = ("item", "urn:example:item:8");
    h.judge(TEXT, &[item]).unwrap();
    h.text_as(&h.worker(), Verb::Delete, &model_iri(&h), &[]);
    let edited = "can we meet on monday to review the draft";
    let page = h.text(
        Verb::Source,
        &why_iri(edited),
        &[("content", edited), item, ("as", "text/html")],
    );
    assert_eq!(page.matches("<main>").count(), 1, "{page}");
    assert_eq!(page.matches("<h1>").count(), 1, "{page}");
    assert!(page.contains("<h1>class pending</h1>"), "{page}");
    let at = page
        .find("<h2>Verdicts on earlier text</h2>\n<p>history: the text changed; verdicts on its earlier text no longer answer for it</p>\n<ul>\n<li>model spam ")
        .unwrap_or_else(|| panic!("{page}"));
    assert!(
        page[at..].contains("retracted=urn:iki:judge:retraction:"),
        "{page}"
    );
    assert!(!page.contains("(decided)"), "nothing decides: {page}");
    assert!(
        !page.contains("<style") && !page.contains("<script"),
        "{page}"
    );
}

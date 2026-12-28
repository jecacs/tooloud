use librecompose_desktop_session::{Host, ProjectCall};
use serde_json::{Value as Json, json};

fn page_request() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn raw(host: &mut Host, request: &str) -> Json {
    serde_json::from_str(&host.answer(request)).unwrap()
}

fn restore_wire(native: &str) -> String {
    format!(
        r#"{{"call":"project",{}"#,
        native.strip_prefix('{').unwrap()
    )
}

fn malformed(host: &mut Host, native: &str) {
    assert!(
        serde_json::from_str::<ProjectCall>(native).is_err(),
        "{native}"
    );
    let answer = raw(host, &restore_wire(native));
    assert_eq!(answer["error"]["reason"], "badCall", "{answer}");
}

#[test]
fn raw_host_and_exported_project_call_require_named_canonical_restore_fields() {
    let host = &mut Host::default();
    let native = json!({
        "action":"restoreVersion","session":"s1","id":"1","revision":"0",
        "operation":"00000000000000000000000000000001",
        "source":"000000000000000000000000000000010000000000000001",
        "head":"000000000000000000000000000000010000000000000001",
        "page":page_request()
    });
    let text = native.to_string();
    let call: ProjectCall = serde_json::from_str(&text).unwrap();
    assert!(!call.requests_quit());
    assert_eq!(host.project(call).unwrap_err().reason, "closedSession");
    assert_eq!(
        raw(host, &restore_wire(&text))["error"]["reason"],
        "closedSession"
    );
    assert!(serde_json::from_str::<ProjectCall>(&restore_wire(&text)).is_err());

    for (field, replacement) in [
        ("action", json!("RestoreVersion")),
        ("session", json!(["s1"])),
        ("id", json!(1)),
        ("revision", json!(0)),
        ("operation", json!(1)),
        ("source", Json::Null),
        ("head", json!(["head"])),
        ("page", json!([1, 8, ["quarter", 0], null, 1, null])),
        ("quit", json!(false)),
        ("discard", json!(false)),
        ("cursor", json!("extra")),
    ] {
        let mut bad = native.clone();
        bad[field] = replacement;
        malformed(host, &bad.to_string());
    }
    for (pointer, replacement) in [
        ("/page/count", json!(0)),
        ("/page/count", json!(17)),
        ("/page/count", json!("8")),
        ("/page/step", json!(["quarter", 0])),
        ("/page/step/base", json!(2)),
    ] {
        let mut bad = native.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        malformed(host, &bad.to_string());
    }
    for (parent, field, replacement) in [
        ("/page", "extra", json!(false)),
        ("/page", "caret", json!(["m1", "0"])),
        ("/page", "caret", json!({"number":1,"onset":0})),
        (
            "/page",
            "caret",
            json!({"number":1,"onset":"first","measure":"m1"}),
        ),
        ("/page/step", "extra", json!(0)),
        ("/page/step", "tuplet", json!([3, 2])),
        (
            "/page/step",
            "tuplet",
            json!({"actual":3,"normal":2,"extra":0}),
        ),
    ] {
        let mut bad = native.clone();
        bad.pointer_mut(parent).unwrap()[field] = replacement;
        malformed(host, &bad.to_string());
    }
    for field in native.as_object().unwrap().keys() {
        let mut missing = native.clone();
        missing.as_object_mut().unwrap().remove(field);
        malformed(host, &missing.to_string());
        let duplicate = format!(r#""{field}":{},"#, native[field]);
        malformed(host, &format!("{{{duplicate}{}", &text[1..]));
    }
    malformed(
        host,
        &text.replace(r#""count":8"#, r#""count":8,"count":8"#),
    );
    malformed(host, &text.replace(r#""dots":0"#, r#""dots":0,"dots":0"#));
    malformed(
        host,
        &text.replace(
            r#""voice":1"#,
            r#""voice":1,"caret":{"number":1,"number":1,"onset":"first"}"#,
        ),
    );

    let ordered = serde_json::to_string(&json!([
        "s1",
        "0",
        "restoreVersion",
        "1",
        native["operation"],
        native["source"],
        native["head"],
        native["page"]
    ]))
    .unwrap();
    assert!(serde_json::from_str::<ProjectCall>(&ordered).is_err());
    assert_eq!(raw(host, &ordered)["error"]["reason"], "badCall");

    // An extension field accepted by the existing List action is still allowed.
    let old = r#"{"action":"list","session":"s1","revision":"0","unused":true}"#;
    assert!(serde_json::from_str::<ProjectCall>(old).is_ok());
    assert_eq!(
        raw(host, &restore_wire(old))["error"]["reason"],
        "closedSession"
    );
}

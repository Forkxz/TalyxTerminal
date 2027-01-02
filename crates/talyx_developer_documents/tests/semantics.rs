use serde_json::json;
use talyx_developer_documents::{decode_source, operation, replace_lines};
#[test]
fn line_edits_keep_original_endings_and_unicode_lines() {
    let edits = json!([{"startLine":2,"endLine":2,"text":"😀\nsecond"}]);
    assert_eq!(
        replace_lines("a\r\nb\r\nc", &edits).unwrap(),
        "a\r\n😀\r\nsecond\r\nc"
    );
    assert_eq!(
        replace_lines("a\u{2028}b\u{0085}c", &edits).unwrap(),
        "a\u{2028}😀\nsecondc"
    );
    assert!(replace_lines("a", &edits).is_err());
    assert!(
        replace_lines(
            "a\nb",
            &json!([{"startLine":1,"endLine":2,"text":"x"},{"startLine":2,"endLine":2,"text":"y"}])
        )
        .is_err()
    );
}
#[test]
fn decode_preserves_bom_rule_and_crlf() {
    assert_eq!(decode_source(b"\xef\xbb\xbfa\r\n").unwrap(), "a\r\n");
    assert_eq!(
        decode_source(b"\xef\xbb\xbf\xef\xbb\xbf").unwrap(),
        "\u{feff}"
    );
    assert!(decode_source(b"a\0b").is_err());
    assert!(decode_source(b"\xed\xa0\x80").is_err());
}
#[test]
fn reload_and_edit_do_not_touch_opaque_fields() {
    let record = json!({"content":"buffer","baseContent":"saved","baseVersion":"v1","externalState":"present","version":7,"opaque":[1,2]});
    let loaded = json!({"content":"new","version":"v2","stat":[1,2],"exists":true});
    let result = operation(
        3,
        json!({"record":record,"loaded":loaded})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        result,
        json!({"changed":true,"patch":{"stat":[1,2],"externalState":"present","conflict":true}})
    );
    let result = operation(
        4,
        json!({"record":record,"content":"updated"})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(result, json!({"content":"updated","version":8}));
}

#[test]
fn history_retention_preserves_stable_order_and_shared_blobs() {
    let input = json!({"files":[
        [{"revisionId":"a","version":"shared","createdAt":"1","size":5},
         {"revisionId":"b","version":"other","createdAt":"2","size":7}],
        [{"revisionId":"c","version":"shared","createdAt":"1","size":5},
         {"revisionId":"d","version":"last","createdAt":"3","size":2}]
    ],"maxBytes":9,"maxRevisions":50});
    // Equal timestamps retain insertion order and a shared blob counts only
    // once until its last reference is retired.
    assert_eq!(
        operation(7, input.to_string().as_bytes()).unwrap(),
        json!([[1], [1]])
    );
}
#[test]
fn checkpoint_positions_are_exact_and_opaque() {
    assert_eq!(
        operation(8, br#"{"sourceKeys":["b","a","c"]}"#).unwrap(),
        json!([1, 0, 2])
    );
    assert_eq!(
        operation(8, br#"{"sourceKeys":["a","a"]}"#).unwrap_err(),
        "duplicate_source"
    );
    assert_eq!(
        operation(
            9,
            br#"{"sourceKeys":["a","b","c"],"selected":["c","a","a"]}"#
        )
        .unwrap(),
        json!([0, 2])
    );
    assert_eq!(
        operation(9, br#"{"sourceKeys":["a"],"selected":["x"]}"#).unwrap_err(),
        "source_unavailable"
    );
    assert_eq!(
        operation(
            10,
            br#"{"revisionIds":["first","second"],"revisionId":"second"}"#
        )
        .unwrap(),
        json!(1)
    );
    assert_eq!(
        operation(11, b"\xef\xbb\xbfhello").unwrap(),
        json!("\u{feff}hello")
    );
}

#[test]
fn portal_classification_dedup_preserves_original_stable_sort() {
    let input = json!({"registered":[{"rootKey":"root-a","moduleId":"external","lastOpened":"2","nameKey":"same"}],
        "candidates":[{"rootKey":"root-a","moduleId":"other","lastOpened":"","nameKey":"a"},
            {"rootKey":"root-b","moduleId":"local","lastOpened":"","nameKey":"b"},
            {"rootKey":"root-c","moduleId":"community","lastOpened":"","nameKey":"c"}],
        "installed":[{"moduleId":"external","nameKey":"e"},{"moduleId":"local","nameKey":"l"},{"moduleId":"community","nameKey":"c"}],
        "sourceIds":["external","community"]});
    assert_eq!(
        operation(14, input.to_string().as_bytes()).unwrap(),
        json!({"local":[{"kind":"registered","index":0},{"kind":"candidate","index":1}],"external":[2]})
    );
    assert_eq!(operation(12,br#"{"projectId":"p","available":true,"identityMatches":false,"readOnly":true,"referenceExists":true}"#).unwrap(),json!({"status":"replaced","contextId":"project:p"}));
    assert_eq!(operation(13,br#"{"items":[{"directory":false,"sortKey":"a"},{"directory":true,"sortKey":"b"},{"directory":true,"sortKey":"b"}]}"#).unwrap(),json!([1,2,0]));
}
